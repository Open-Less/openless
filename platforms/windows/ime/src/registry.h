#pragma once

#include <windows.h>

HRESULT RegisterOpenLessTextService(HINSTANCE module);
HRESULT UnregisterOpenLessTextService(HINSTANCE module);

HRESULT ApplyOpenLessSetup(const wchar_t *action, const wchar_t *root, const wchar_t *x64,
                            const wchar_t *x86, const wchar_t *msi_product);
