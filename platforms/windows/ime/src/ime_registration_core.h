#pragma once

#include <cstdint>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace openless::ime_reg {

inline constexpr int32_t kOk = 0;
inline constexpr int32_t kErrInvalidArg = static_cast<int32_t>(0x80070057u);
inline constexpr int32_t kErrAccessDenied = static_cast<int32_t>(0x80070005u);
inline constexpr int32_t kErrInvalidData = static_cast<int32_t>(0x8007000Du);
inline constexpr int32_t kErrGenFailure = static_cast<int32_t>(0x8007001Fu);

enum class View { X64, X86 };
enum class OwnerCheck { Owned, NotOwned, Absent, Uncertain };
enum class ValidDllStatus { Valid, Invalid, Uncertain };

enum class FileIdStatus { Ok, NotFound, ReparseOrDir, Error };
struct FileIdentity {
  uint32_t volume = 0;
  uint32_t index_hi = 0;
  uint32_t index_lo = 0;
};

struct ComState {
  bool exists = false;
  std::wstring server_path;
  bool server_expand_sz = false;
  std::wstring threading_model;
  bool threading_model_expand_sz = false;
};

struct ReadComResult {
  bool ok = false;
  ComState state;
};

struct ReadTipResult {
  bool ok = false;
  bool root_present = false;
  bool profile_present = false;
};

struct RollbackSpec {
  std::wstring install_root;
  std::wstring new_x64_dll;
  std::wstring new_x86_dll;
  ComState prev_x64;
  ComState prev_x86;
  bool prev_tip_present = false;
};

struct InstallTarget {
  View view;
  std::wstring norm_dll;
};

struct Ports {
  virtual ~Ports() = default;
  virtual bool paths_equal(std::wstring_view a, std::wstring_view b) const = 0;
  virtual bool expand_path(std::wstring_view raw, bool is_expand_sz, std::wstring &out) const = 0;
  virtual ReadComResult read_com(View view) const = 0;
  // First user-visible mutation MUST be the owner path (InprocServer32 default).
  // If key creation or the owner-path write fails, clean up only newly-created empty keys.
  virtual int32_t write_com(View view, const ComState &state) = 0;
  virtual int32_t delete_com(View view) = 0;
  virtual ReadTipResult read_tip_state() const = 0;
  virtual int32_t register_shared_tip() = 0;
  virtual int32_t unregister_shared_tip() = 0;
  virtual FileIdStatus file_id(std::wstring_view path, FileIdentity &id) const = 0;
  OwnerCheck check_owner(View view, std::wstring_view expected, bool installer) const;
  virtual ValidDllStatus check_valid_openless_dll(View view, std::wstring_view path) const = 0;
  virtual int32_t delete_or_defer_file(std::wstring_view path) = 0;
};

inline wchar_t AsciiLower(wchar_t ch) {
  return (ch >= L'A' && ch <= L'Z') ? static_cast<wchar_t>(ch - L'A' + L'a') : ch;
}

inline std::wstring ToAsciiLower(std::wstring_view value) {
  std::wstring result;
  result.reserve(value.size());
  for (wchar_t ch : value) result.push_back(AsciiLower(ch));
  return result;
}

inline bool IsAsciiAlpha(wchar_t ch) {
  return (ch >= L'a' && ch <= L'z') || (ch >= L'A' && ch <= L'Z');
}

inline bool HasForbiddenPathChars(std::wstring_view value) {
  for (wchar_t ch : value) {
    if (ch < 0x20 || ch == L'"' || ch == L'*' || ch == L'?' || ch == L'<' || ch == L'>' ||
        ch == L'|') {
      return true;
    }
  }
  return false;
}

inline bool IsOpenLessDllBasename(std::wstring_view name) {
  if (name.empty() || name == L"." || name == L".." || name.back() == L'.' || name.back() == L' ') {
    return false;
  }
  for (wchar_t ch : name) {
    if (ch < 0x20 || ch == L'\\' || ch == L'/' || ch == L':' || ch == L'"' || ch == L'*' ||
        ch == L'?' || ch == L'<' || ch == L'>' || ch == L'|') {
      return false;
    }
  }
  const std::wstring lower = ToAsciiLower(name);
  if (lower == L"openlessime.dll") return true;
  constexpr std::wstring_view kPrefix = L"openlessime-";
  constexpr std::wstring_view kSuffix = L".dll";
  return lower.size() > kPrefix.size() + kSuffix.size() &&
         lower.compare(0, kPrefix.size(), kPrefix) == 0 &&
         lower.compare(lower.size() - kSuffix.size(), kSuffix.size(), kSuffix) == 0;
}

inline bool NormalizeWindowsPath(std::wstring_view raw, std::wstring &out) {
  out.clear();
  if (raw.empty()) return false;
  std::wstring_view stripped = raw;
  // Permit '?' only in the literal Win32 extended-length drive prefix \\?\C:\...
  if (stripped.size() >= 7 && stripped.compare(0, 4, L"\\\\?\\") == 0 &&
      IsAsciiAlpha(stripped[4]) && stripped[5] == L':' &&
      (stripped[6] == L'\\' || stripped[6] == L'/')) {
    stripped.remove_prefix(4);
  }
  if (HasForbiddenPathChars(stripped)) return false;

  std::wstring work;
  work.reserve(stripped.size());
  for (wchar_t ch : stripped) work.push_back(ch == L'/' ? L'\\' : ch);
  if (work.size() < 3 || !IsAsciiAlpha(work[0]) || work[1] != L':' || work[2] != L'\\') {
    return false;
  }
  for (size_t i = 2; i < work.size(); ++i) {
    if (work[i] == L':') return false;
  }

  std::vector<std::wstring_view> segments;
  for (size_t pos = 3; pos < work.size();) {
    while (pos < work.size() && work[pos] == L'\\') ++pos;
    if (pos >= work.size()) break;
    const size_t start = pos;
    while (pos < work.size() && work[pos] != L'\\') ++pos;
    const std::wstring_view seg(work.data() + start, pos - start);
    if (seg == L".") continue;
    if (seg == L"..") return false;
    segments.push_back(seg);
  }

  out.reserve(work.size());
  out.push_back(AsciiLower(work[0]));
  out.append(L":\\");
  for (size_t i = 0; i < segments.size(); ++i) {
    if (i > 0) out.push_back(L'\\');
    out.append(segments[i]);
  }
  return true;
}

inline OwnerCheck Ports::check_owner(View view, std::wstring_view expected, bool installer) const {
  const auto current = read_com(view);
  if (!current.ok) return OwnerCheck::Uncertain;
  if (!current.state.exists) return OwnerCheck::Absent;
  std::wstring expanded, installed, actual;
  if (!expand_path(current.state.server_path, current.state.server_expand_sz, expanded) ||
      !NormalizeWindowsPath(expected, installed)) {
    return OwnerCheck::Uncertain;
  }
  if (!NormalizeWindowsPath(expanded, actual)) return OwnerCheck::NotOwned;

  // Different versions can be hard links. Only the installer that owns this
  // exact path can remove its registration, even when its DLL is missing.
  const bool exact = paths_equal(installed, actual);
  if (installer && !exact) return OwnerCheck::NotOwned;
  FileIdentity registered{}, caller{};
  const auto status = file_id(actual, registered);
  if (status == FileIdStatus::NotFound) {
    return installer && exact ? OwnerCheck::Owned : OwnerCheck::NotOwned;
  }
  if (status != FileIdStatus::Ok) return OwnerCheck::Uncertain;
  if (exact) return OwnerCheck::Owned;

  // Standalone regsvr32 may have loaded an 8.3 alias of the live DLL.
  const auto self = file_id(installed, caller);
  if (self == FileIdStatus::NotFound) return OwnerCheck::NotOwned;
  if (self != FileIdStatus::Ok) return OwnerCheck::Uncertain;
  return registered.volume == caller.volume && registered.index_hi == caller.index_hi &&
                 registered.index_lo == caller.index_lo
             ? OwnerCheck::Owned : OwnerCheck::NotOwned;
}

inline std::wstring JoinPath(std::wstring_view base, std::wstring_view child) {
  std::wstring result(base);
  if (!result.empty() && result.back() != L'\\') result.push_back(L'\\');
  result.append(child);
  return result;
}

inline std::wstring ViewFolderName(View view) { return view == View::X64 ? L"x64" : L"x86"; }
inline View OppositeView(View view) { return view == View::X64 ? View::X86 : View::X64; }
inline std::wstring ViewDllDirectory(std::wstring_view norm_root, View view) {
  return JoinPath(JoinPath(norm_root, L"windows-ime"), ViewFolderName(view));
}

inline ComState MakeComState(std::wstring_view server_path) {
  return ComState{true, std::wstring(server_path), false, L"Apartment", false};
}

inline bool IsDirectChildPath(std::wstring_view norm_dir, std::wstring_view norm_file,
                              const Ports &ports, std::wstring_view &basename) {
  if (norm_dir.empty() || norm_file.empty()) return false;
  std::wstring_view dir = norm_dir;
  while (dir.size() > 3 && dir.back() == L'\\') dir.remove_suffix(1);
  const size_t sep = norm_file.rfind(L'\\');
  if (sep == std::wstring_view::npos || sep + 1 >= norm_file.size()) return false;
  std::wstring_view parent = norm_file.substr(0, sep);
  if (parent.size() == 2 && IsAsciiAlpha(parent[0]) && parent[1] == L':') {
    parent = norm_file.substr(0, 3);
  }
  if (!ports.paths_equal(parent, dir)) return false;
  basename = norm_file.substr(sep + 1);
  return true;
}

inline bool ValidateInstallPaths(std::wstring_view root, std::wstring_view x64,
                                 std::wstring_view x86, const Ports &ports,
                                 std::wstring &norm_root, std::wstring &norm_x64,
                                 std::wstring &norm_x86) {
  if (!NormalizeWindowsPath(root, norm_root) || !NormalizeWindowsPath(x64, norm_x64) ||
      !NormalizeWindowsPath(x86, norm_x86)) {
    return false;
  }
  std::wstring_view x64_base, x86_base;
  return IsDirectChildPath(ViewDllDirectory(norm_root, View::X64), norm_x64, ports, x64_base) &&
         IsDirectChildPath(ViewDllDirectory(norm_root, View::X86), norm_x86, ports, x86_base) &&
         IsOpenLessDllBasename(x64_base) && IsOpenLessDllBasename(x86_base);
}

inline bool IsOpenLessDllPathForView(View view, std::wstring_view raw_path,
                                     std::wstring &norm_out) {
  if (!NormalizeWindowsPath(raw_path, norm_out)) return false;
  const size_t sep = norm_out.rfind(L'\\');
  if (sep == std::wstring::npos || sep + 1 >= norm_out.size()) return false;
  if (!IsOpenLessDllBasename(std::wstring_view(norm_out.data() + sep + 1, norm_out.size() - sep - 1))) {
    return false;
  }
  const std::wstring tail = L"\\windows-ime\\" + ViewFolderName(view);
  return sep >= tail.size() &&
         ToAsciiLower(std::wstring_view(norm_out.data() + sep - tail.size(), tail.size())) == tail;
}

inline bool ComStatesMatchPath(const ComState &expected, const ComState &actual,
                               const Ports &ports) {
  if (!expected.exists || !actual.exists) return false;
  std::wstring exp_s, act_s, exp_n, act_n;
  return ports.expand_path(expected.server_path, expected.server_expand_sz, exp_s) &&
         ports.expand_path(actual.server_path, actual.server_expand_sz, act_s) &&
         NormalizeWindowsPath(exp_s, exp_n) && NormalizeWindowsPath(act_s, act_n) &&
         ports.paths_equal(exp_n, act_n);
}

inline bool ValidatePreviousComState(View view, const ComState &prev, const Ports &ports) {
  if (!prev.exists) return true;
  if (prev.server_path.empty() || HasForbiddenPathChars(prev.server_path) ||
      HasForbiddenPathChars(prev.threading_model)) {
    return false;
  }
  std::wstring expanded, norm_prev;
  if (!ports.expand_path(prev.server_path, prev.server_expand_sz, expanded) ||
      !IsOpenLessDllPathForView(view, expanded, norm_prev)) {
    return false;
  }
  const ValidDllStatus status = ports.check_valid_openless_dll(view, norm_prev);
  if (status == ValidDllStatus::Valid) return true;
  if (status == ValidDllStatus::Uncertain) return false;
  // During MSI afterInstallInitialize rollback, RemoveExistingProducts has not yet
  // restored old DLL files; allow restoring absent paths only, never invalid existing files.
  FileIdentity ignored;
  return ports.file_id(norm_prev, ignored) == FileIdStatus::NotFound;
}

inline ValidDllStatus CheckViewValidOwner(View view, const Ports &ports) {
  const ReadComResult res = ports.read_com(view);
  if (!res.ok) return ValidDllStatus::Uncertain;
  if (!res.state.exists || res.state.server_path.empty()) return ValidDllStatus::Invalid;
  std::wstring expanded;
  if (!ports.expand_path(res.state.server_path, res.state.server_expand_sz, expanded)) {
    return ValidDllStatus::Uncertain;
  }
  return ports.check_valid_openless_dll(view, expanded);
}

inline int32_t RestoreViewIfStillOwned(View view, std::wstring_view attempted_path,
                                       const ComState &previous, Ports &ports) {
  const OwnerCheck owner = ports.check_owner(view, attempted_path, true);
  if (owner == OwnerCheck::Uncertain) return kErrAccessDenied;
  if (owner != OwnerCheck::Owned) return kOk;
  return previous.exists ? ports.write_com(view, previous) : ports.delete_com(view);
}

// Retires only the exact superseded owner under this install directory after commit.
// Never scans directories, deletes unknown DLLs, or aborts a healthy install.
inline void RetireSupersededOwner(View view, std::wstring_view norm_root,
                                  const ComState &previous, Ports &ports) {
  if (norm_root.empty() || !previous.exists || previous.server_path.empty()) return;
  std::wstring expanded, norm_prev;
  if (!ports.expand_path(previous.server_path, previous.server_expand_sz, expanded) ||
      !NormalizeWindowsPath(expanded, norm_prev)) {
    return;
  }
  std::wstring_view base;
  if (!IsDirectChildPath(ViewDllDirectory(norm_root, view), norm_prev, ports, base) ||
      !IsOpenLessDllBasename(base) ||
      ports.check_valid_openless_dll(view, norm_prev) != ValidDllStatus::Valid) {
    return;
  }
  const OwnerCheck current = ports.check_owner(view, norm_prev, true);
  if (current == OwnerCheck::Owned || current == OwnerCheck::Uncertain) return;
  ports.delete_or_defer_file(norm_prev);
}

inline void RollbackAttempt(const std::vector<InstallTarget> &targets, size_t attempted_count,
                            const std::vector<ComState> &previous, bool attempted_tip,
                            bool prev_tip_present, Ports &ports) {
  for (size_t i = attempted_count; i-- > 0;) {
    RestoreViewIfStillOwned(targets[i].view, targets[i].norm_dll, previous[i], ports);
  }
  if (!attempted_tip) return;
  if (!prev_tip_present) {
    if (CheckViewValidOwner(View::X64, ports) == ValidDllStatus::Invalid &&
        CheckViewValidOwner(View::X86, ports) == ValidDllStatus::Invalid) {
      ports.unregister_shared_tip();
    }
    return;
  }
  for (size_t i = 0; i < targets.size(); ++i) {
    const ReadComResult after = ports.read_com(targets[i].view);
    if (after.ok && ComStatesMatchPath(previous[i], after.state, ports)) {
      ports.register_shared_tip();
      return;
    }
  }
}

inline int32_t InstallViews(const std::vector<InstallTarget> &targets,
                            std::wstring_view norm_root, bool retire_previous, Ports &ports) {
  for (const auto &t : targets) {
    if (ports.check_valid_openless_dll(t.view, t.norm_dll) != ValidDllStatus::Valid) {
      return kErrInvalidData;
    }
  }
  std::vector<ComState> previous(targets.size());
  for (size_t i = 0; i < targets.size(); ++i) {
    const ReadComResult prev = ports.read_com(targets[i].view);
    if (!prev.ok) return kErrAccessDenied;
    previous[i] = prev.state;
  }
  const ReadTipResult prev_tip = ports.read_tip_state();
  if (!prev_tip.ok) return kErrAccessDenied;

  size_t attempted_count = 0;
  bool attempted_tip = false;
  int32_t hr = kOk;
  for (; attempted_count < targets.size(); ++attempted_count) {
    hr = ports.write_com(targets[attempted_count].view,
                         MakeComState(targets[attempted_count].norm_dll));
    if (hr != kOk) {
      // Include the failed view so any partial write after InprocServer32 default is undone.
      ++attempted_count;
      break;
    }
  }
  if (hr == kOk) {
    attempted_tip = true;
    hr = ports.register_shared_tip();
  }
  if (hr != kOk) {
    RollbackAttempt(targets, attempted_count, previous, attempted_tip, prev_tip.profile_present,
                    ports);
    return hr;
  }
  if (retire_previous) {
    for (size_t i = 0; i < targets.size(); ++i) {
      RetireSupersededOwner(targets[i].view, norm_root, previous[i], ports);
    }
  }
  return kOk;
}

inline int32_t InstallSingleView(View view, std::wstring_view raw_dll_path, Ports &ports) {
  std::wstring norm_dll;
  if (!NormalizeWindowsPath(raw_dll_path, norm_dll)) return kErrInvalidArg;
  return InstallViews({{view, std::move(norm_dll)}}, L"", false, ports);
}

inline int32_t InstallPair(std::wstring_view install_root, std::wstring_view x64_dll,
                           std::wstring_view x86_dll, Ports &ports,
                           bool retire_previous = false) {
  std::wstring norm_root, norm_x64, norm_x86;
  if (!ValidateInstallPaths(install_root, x64_dll, x86_dll, ports, norm_root, norm_x64,
                            norm_x86)) {
    return kErrInvalidArg;
  }
  return InstallViews({{View::X64, std::move(norm_x64)}, {View::X86, std::move(norm_x86)}},
                      norm_root, retire_previous, ports);
}

inline int32_t UnregisterSingleView(View view, std::wstring_view raw_dll_path, Ports &ports) {
  std::wstring norm_dll;
  if (!NormalizeWindowsPath(raw_dll_path, norm_dll)) return kErrInvalidArg;
  const OwnerCheck owner = ports.check_owner(view, norm_dll, false);
  if (owner == OwnerCheck::Uncertain) return kErrAccessDenied;
  if (owner != OwnerCheck::Owned) return kOk;

  const ValidDllStatus other = CheckViewValidOwner(OppositeView(view), ports);
  if (other == ValidDllStatus::Uncertain) return kErrAccessDenied;
  if (other == ValidDllStatus::Invalid) {
    const int32_t tip_hr = ports.unregister_shared_tip();
    if (tip_hr != kOk) return tip_hr;
  }
  return ports.delete_com(view);
}

inline int32_t RollbackPair(const RollbackSpec &spec, Ports &ports) {
  std::wstring norm_root, norm_x64, norm_x86;
  if (!ValidateInstallPaths(spec.install_root, spec.new_x64_dll, spec.new_x86_dll, ports, norm_root,
                            norm_x64, norm_x86)) {
    return kErrInvalidArg;
  }
  const bool prev_x64_ok = ValidatePreviousComState(View::X64, spec.prev_x64, ports);
  const bool prev_x86_ok = ValidatePreviousComState(View::X86, spec.prev_x86, ports);
  int32_t first_error = kOk;
  auto record = [&](int32_t hr) {
    if (hr != kOk && first_error == kOk) first_error = hr;
  };

  auto restore_view = [&](View view, std::wstring_view new_path, const ComState &prev,
                          bool prev_ok) {
    if (!prev_ok) {
      record(kErrInvalidData);
      return;
    }
    const OwnerCheck owner = ports.check_owner(view, new_path, true);
    if (owner == OwnerCheck::Uncertain) {
      record(kErrAccessDenied);
      return;
    }
    if (owner == OwnerCheck::Owned) {
      record(prev.exists ? ports.write_com(view, prev) : ports.delete_com(view));
    } else if (owner == OwnerCheck::Absent && prev.exists) {
      record(ports.write_com(view, prev));
    }
  };

  restore_view(View::X86, norm_x86, spec.prev_x86, prev_x86_ok);
  restore_view(View::X64, norm_x64, spec.prev_x64, prev_x64_ok);

  if (spec.prev_tip_present) {
    const ReadComResult after_x64 = ports.read_com(View::X64);
    const ReadComResult after_x86 = ports.read_com(View::X86);
    if (!after_x64.ok || !after_x86.ok) {
      record(kErrAccessDenied);
      return first_error;
    }
    if ((prev_x64_ok && ComStatesMatchPath(spec.prev_x64, after_x64.state, ports)) ||
        (prev_x86_ok && ComStatesMatchPath(spec.prev_x86, after_x86.state, ports))) {
      record(ports.register_shared_tip());
    }
    return first_error;
  }

  const ValidDllStatus x64_valid = CheckViewValidOwner(View::X64, ports);
  const ValidDllStatus x86_valid = CheckViewValidOwner(View::X86, ports);
  if (x64_valid == ValidDllStatus::Invalid && x86_valid == ValidDllStatus::Invalid) {
    record(ports.unregister_shared_tip());
  } else if (x64_valid == ValidDllStatus::Uncertain || x86_valid == ValidDllStatus::Uncertain) {
    record(kErrAccessDenied);
  }
  return first_error;
}

inline int32_t UninstallPair(std::wstring_view install_root, std::wstring_view expected_x64,
                             std::wstring_view expected_x86, Ports &ports) {
  std::wstring norm_root, norm_x64, norm_x86;
  if (!ValidateInstallPaths(install_root, expected_x64, expected_x86, ports, norm_root, norm_x64,
                            norm_x86)) {
    return kErrInvalidArg;
  }
  const OwnerCheck x64_owner = ports.check_owner(View::X64, norm_x64, true);
  const OwnerCheck x86_owner = ports.check_owner(View::X86, norm_x86, true);
  if (x64_owner == OwnerCheck::Uncertain || x86_owner == OwnerCheck::Uncertain) {
    return kErrAccessDenied;
  }

  const bool own_x64 = x64_owner == OwnerCheck::Owned;
  const bool own_x86 = x86_owner == OwnerCheck::Owned;
  if (!own_x64 && !own_x86) return kOk;

  bool keep_shared_tip = false;
  auto check_other = [&](View view, OwnerCheck owner) {
    if (owner != OwnerCheck::NotOwned) return true;
    const ValidDllStatus status = CheckViewValidOwner(view, ports);
    if (status == ValidDllStatus::Uncertain) return false;
    keep_shared_tip = keep_shared_tip || status == ValidDllStatus::Valid;
    return true;
  };
  if ((!own_x64 && !check_other(View::X64, x64_owner)) ||
      (!own_x86 && !check_other(View::X86, x86_owner))) {
    return kErrAccessDenied;
  }
  if (!keep_shared_tip) {
    const int32_t tip_hr = ports.unregister_shared_tip();
    if (tip_hr != kOk) return tip_hr;
  }
  if (own_x86) {
    const int32_t hr = ports.delete_com(View::X86);
    if (hr != kOk) return hr;
  }
  if (own_x64) {
    const int32_t hr = ports.delete_com(View::X64);
    if (hr != kOk) return hr;
  }
  // Exact DLL lifetime is owned by the installer; never prune or scan directories here.
  return kOk;
}

} // namespace openless::ime_reg
