#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>
#include <softpub.h>
#include <wintrust.h>
#include <string>
#include <atomic>

extern "C" {
wchar_t *ol_folder(bool roaming) {
    PWSTR value=nullptr;
    if (FAILED(SHGetKnownFolderPath(roaming ? FOLDERID_RoamingAppData : FOLDERID_LocalAppData,0,nullptr,&value))) return nullptr;
    return value;
}
void ol_free(void *value) { CoTaskMemFree(value); }

unsigned ol_identity(const wchar_t *exe) {
    HICON icon=nullptr;
    unsigned flags=0;
    if (ExtractIconExW(exe,0,&icon,nullptr,1) && icon) { flags|=1; DestroyIcon(icon); }
    WINTRUST_FILE_INFO file{};
    file.cbStruct=sizeof(file);
    file.pcwszFilePath=exe;
    WINTRUST_DATA policy{};
    policy.cbStruct=sizeof(policy);
    policy.dwUIChoice=WTD_UI_NONE;
    policy.fdwRevocationChecks=WTD_REVOKE_NONE;
    policy.dwUnionChoice=WTD_CHOICE_FILE;
    policy.pFile=&file;
    policy.dwStateAction=WTD_STATEACTION_VERIFY;
    policy.dwProvFlags=WTD_CACHE_ONLY_URL_RETRIEVAL;
    GUID action=WINTRUST_ACTION_GENERIC_VERIFY_V2;
    if (WinVerifyTrust(nullptr,&action,&policy)==ERROR_SUCCESS) flags|=2;
    policy.dwStateAction=WTD_STATEACTION_CLOSE;
    WinVerifyTrust(nullptr,&action,&policy);
    DWORD handle=0;
    DWORD size=GetFileVersionInfoSizeW(exe,&handle);
    if (size) flags|=4;
    return flags;
}

static constexpr auto runKey = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
int ol_read_login(wchar_t *command, DWORD capacity) {
    DWORD bytes = capacity * sizeof(wchar_t);
    auto result = RegGetValueW(HKEY_CURRENT_USER,runKey,L"OpenLess",RRF_RT_REG_SZ,nullptr,command,&bytes);
    if (result == ERROR_FILE_NOT_FOUND || result == ERROR_PATH_NOT_FOUND) return 0;
    return result == ERROR_SUCCESS ? 1 : -1;
}

bool ol_write_login(const wchar_t *command) {
    if (!command) {
        auto result = RegDeleteKeyValueW(HKEY_CURRENT_USER,runKey,L"OpenLess");
        return result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND || result == ERROR_PATH_NOT_FOUND;
    }
    auto length = DWORD((wcslen(command)+1)*sizeof(wchar_t));
    return RegSetKeyValueW(HKEY_CURRENT_USER,runKey,L"OpenLess",REG_SZ,command,length) == ERROR_SUCCESS;
}

bool ol_mic_denied(bool machine, bool desktop) {
    constexpr auto key = L"Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";
    const auto path = std::wstring(key) + (desktop ? L"\\NonPackaged" : L"");
    wchar_t access[32]={};
    DWORD size=sizeof(access);
    auto root = machine ? HKEY_LOCAL_MACHINE : HKEY_CURRENT_USER;
    return RegGetValueW(root,path.c_str(),L"Value",RRF_RT_REG_SZ,nullptr,access,&size)==ERROR_SUCCESS &&
        !_wcsicmp(access,L"Deny");
}

bool ol_open(const wchar_t *command,bool reveal) {
    if (!reveal) return INT_PTR(ShellExecuteW(nullptr,L"open",command,nullptr,nullptr,SW_SHOWNORMAL))>32;
    PIDLIST_ABSOLUTE path=ILCreateFromPathW(command);
    if (!path) return false;
    HRESULT status=SHOpenFolderAndSelectItems(path,0,nullptr,0);
    ILFree(path);
    return SUCCEEDED(status);
}

bool ol_dpi() {
    return SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) ||
        AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(),DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
}
unsigned ol_scale(HWND window){ return GetDpiForWindow(window); }
bool ol_window(HWND window,int action,bool floating) {
    DWORD pid;
    if (!GetWindowThreadProcessId(window,&pid) || pid!=GetCurrentProcessId()) return false;
    if (action==1) {ShowWindow(window,SW_HIDE);return true;}
    if (floating && !SetWindowPos(window,HWND_TOPMOST,0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE)) return false;
    ShowWindow(window,action==2?SW_SHOW:SW_SHOWNOACTIVATE);
    return action!=2 || SetForegroundWindow(window);
}

void ol_action(size_t);
static constexpr UINT trayEvent=WM_APP+17;
static NOTIFYICONDATAW tray{};
static LRESULT CALLBACK trayProc(HWND w,UINT msg,WPARAM wp,LPARAM lp) {
    if (msg==trayEvent) {
        if (lp==WM_LBUTTONUP) ol_action(0);
        if (lp==WM_RBUTTONUP) {
            HMENU menu=CreatePopupMenu();
            const wchar_t *items[]={L"Open OpenLess",L"Settings",L"Start Dictation",L"Stop Dictation",L"Cancel Dictation",L"Quit"};
            for (UINT i=0;i<6;i++) AppendMenuW(menu,MF_STRING,i+1,items[i]);
            POINT pt; GetCursorPos(&pt);
            SetForegroundWindow(w);
            int id=TrackPopupMenu(menu,TPM_RETURNCMD|TPM_RIGHTBUTTON,pt.x,pt.y,0,w,nullptr);
            DestroyMenu(menu);
            if (id) ol_action(id-1);
        }
        return 0;
    }
    return DefWindowProcW(w,msg,wp,lp);
}
bool ol_tray(const wchar_t *text,bool notify) {
    if (!text) {
        if (tray.hWnd) {
            Shell_NotifyIconW(NIM_DELETE,&tray);
            DestroyWindow(tray.hWnd);
            DestroyIcon(tray.hIcon);
            tray={};
        }
        return true;
    }
    if (!tray.hWnd) {
        WNDCLASSW cls{};
        cls.hInstance=GetModuleHandleW(nullptr);
        cls.lpfnWndProc=trayProc;
        cls.lpszClassName=L"OpenLessTray";
        if (!RegisterClassW(&cls) && GetLastError()!=ERROR_CLASS_ALREADY_EXISTS) return false;
        tray.hWnd=CreateWindowExW(WS_EX_TOOLWINDOW,cls.lpszClassName,L"",WS_POPUP,0,0,0,0,nullptr,nullptr,cls.hInstance,nullptr);
        if (!tray.hWnd) return false;
        tray.cbSize=sizeof(tray);
        tray.uID=1;
        tray.uFlags=NIF_ICON|NIF_MESSAGE|NIF_TIP;
        tray.uCallbackMessage=trayEvent;
        wchar_t path[32768]={};
        GetModuleFileNameW(nullptr,path,32768);
        ExtractIconExW(path,0,nullptr,&tray.hIcon,1);
        lstrcpynW(tray.szTip,L"OpenLess",128);
        if (!tray.hIcon || !Shell_NotifyIconW(NIM_ADD,&tray)) {
            ol_tray(nullptr,false); return false;
        }
    }
    tray.uFlags=notify ? NIF_INFO : NIF_TIP;
    if (notify) {
        lstrcpynW(tray.szInfoTitle,L"OpenLess",64);
        lstrcpynW(tray.szInfo,text,256);
        tray.dwInfoFlags=NIIF_INFO;
    } else lstrcpynW(tray.szTip,text,128);
    return Shell_NotifyIconW(NIM_MODIFY,&tray);
}

bool ol_key(unsigned short,bool,bool);
static LRESULT CALLBACK keyboard(int code,WPARAM message,LPARAM lp) {
    if (code==HC_ACTION) {
        auto event=reinterpret_cast<const KBDLLHOOKSTRUCT*>(lp);
        if (!(event->flags&LLKHF_INJECTED)) {
            auto vk=event->vkCode;
            unsigned short usage=0;
            if (vk>=VK_F1 && vk<=VK_F12) usage=static_cast<unsigned short>(58+vk-VK_F1);
            if (vk>='A' && vk<='Z') usage=static_cast<unsigned short>(vk-'A'+4);
            if (vk>='0' && vk<='9') usage=static_cast<unsigned short>(vk=='0'?39:vk-'1'+30);
            switch(vk) {
              case VK_LCONTROL:usage=224;break; case VK_RCONTROL:usage=228;break;
              case VK_LSHIFT:usage=225;break; case VK_RSHIFT:usage=229;break;
              case VK_LMENU:usage=226;break; case VK_RMENU:usage=230;break;
              case VK_LWIN:usage=227;break; case VK_RWIN:usage=231;break;
              case VK_ESCAPE:usage=41;break; case VK_SPACE:usage=44;break;
              case VK_RETURN:usage=40;break; case VK_TAB:usage=43;break;
            }
            bool modified = usage == 40 && ((event->flags & LLKHF_EXTENDED) ||
                ((GetAsyncKeyState(VK_SHIFT) | GetAsyncKeyState(VK_CONTROL) | GetAsyncKeyState(VK_MENU) |
                  GetAsyncKeyState(VK_LWIN) | GetAsyncKeyState(VK_RWIN)) & 0x8000));
            if (usage && ol_key(usage,!(event->flags&LLKHF_UP),modified)) return 1;
        }
    }
    return CallNextHookEx(nullptr,code,message,lp);
}
static HANDLE ready,thread;
static DWORD loopId;
static std::atomic_bool installed;
static DWORD WINAPI runHook(LPVOID) {
    MSG msg;
    PeekMessageW(&msg,nullptr,0,0,PM_NOREMOVE);
    auto hook=SetWindowsHookExW(WH_KEYBOARD_LL,keyboard,GetModuleHandleW(nullptr),0);
    installed=hook!=nullptr;
    SetEvent(ready);
    if (hook) {
        while(GetMessageW(&msg,nullptr,0,0)>0) {TranslateMessage(&msg);DispatchMessageW(&msg);}
        UnhookWindowsHookEx(hook);
    }
    return 0;
}
bool ol_tap(bool enable) {
    if (enable) {
        if(thread) return false;
        ready=CreateEventW(nullptr,TRUE,FALSE,nullptr);
        if(!ready) return false;
        thread=CreateThread(nullptr,0,runHook,nullptr,0,&loopId);
        if(thread) WaitForSingleObject(ready,INFINITE);
        CloseHandle(ready);
        if (!thread) return false;
        if (installed) return true;
    }
    if (thread) {
        PostThreadMessageW(loopId,WM_QUIT,0,0);
        WaitForSingleObject(thread,INFINITE);
        CloseHandle(thread);
        thread=nullptr;
    }
    return !enable;
}
}
