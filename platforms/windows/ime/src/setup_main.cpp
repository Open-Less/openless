#include "registry.h"

#include <shellapi.h>

// The installer supplies only its own paths and, for MSI, its product code.
// Previous owners are read from the machine, never from command-line properties.
int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int) {
  int argc = 0;
  LPWSTR *args = CommandLineToArgvW(GetCommandLineW(), &argc);
  if (!args) return ERROR_INVALID_PARAMETER;
  HRESULT result = E_INVALIDARG;
  if (argc == 5 || argc == 6) {
    result = ApplyOpenLessSetup(args[1], args[2], args[3], args[4], argc == 6 ? args[5] : nullptr);
  }
  LocalFree(args);
  if (SUCCEEDED(result)) return ERROR_SUCCESS;
  const int code = HRESULT_CODE(result);
  return code ? code : ERROR_INSTALL_FAILURE;
}
