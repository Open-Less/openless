#include <windows.h>
#include <shellapi.h>
#include <objbase.h>
#include <string>
#include <vector>

struct Focus {
    HWND window=nullptr,control=nullptr;
    DWORD pid=0,start=0,end=0,editedStart=0,editedEnd=0;
    std::wstring app,value;
    RECT caret{};
    bool terminal=false;
};

static bool message(HWND control,UINT op,WPARAM w,LPARAM l,DWORD_PTR &value){
    return SendMessageTimeoutW(control,op,w,l,SMTO_ABORTIFHUNG|SMTO_BLOCK,300,&value)!=0;
}

static bool capture(Focus& f) {
    f.window=GetForegroundWindow();
    auto thread=GetWindowThreadProcessId(f.window,&f.pid);
    GUITHREADINFO info{};
    info.cbSize=sizeof(info);
    if (!thread || !GetGUIThreadInfo(thread,&info) || !info.hwndFocus) return false;
    f.control=info.hwndFocus;
    f.caret=info.rcCaret;
    DWORD controlPid;
    if (!GetWindowThreadProcessId(f.control,&controlPid) || controlPid!=f.pid) return false;
    auto process=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,f.pid);
    if(!process) return false;
    wchar_t path[32768]; DWORD length=32768;
    bool found=QueryFullProcessImageNameW(process,0,path,&length);
    CloseHandle(process);
    if(!found) return false;
    f.app=path;
    auto name=wcsrchr(path,L'\\');
    if(!name) return false;
    ++name;
    f.terminal=!_wcsicmp(name,L"WindowsTerminal.exe") || !_wcsicmp(name,L"conhost.exe") || !_wcsicmp(name,L"wezterm-gui.exe");
    if (f.terminal) return info.hwndCaret!=nullptr && GetForegroundWindow()==f.window;
    wchar_t klass[128]={};
    if (!GetClassNameW(f.control,klass,128) || _wcsicmp(klass,L"Edit") || (GetWindowLongW(f.control,GWL_STYLE)&ES_PASSWORD)) return false;
    DWORD_PTR count=0;
    if (!message(f.control,WM_GETTEXTLENGTH,0,0,count) || count>8*1024*1024) return false;
    std::vector<wchar_t> value(count+1);
    DWORD_PTR read=0;
    if(!message(f.control,WM_GETTEXT,count+1,LPARAM(value.data()),read) || read!=count) return false;
    f.value.assign(value.data(),read);
    if (!message(f.control,EM_GETSEL,WPARAM(&f.start),LPARAM(&f.end),read) || f.start>f.end || f.end>count) return false;
    f.editedStart=f.start;
    f.editedEnd=f.end;
    return GetForegroundWindow()==f.window;
}
static bool same(const Focus& a,const Focus& b,bool exact=true){
    return a.window==b.window && a.control==b.control && a.pid==b.pid && a.app==b.app &&
        (!exact || (a.value==b.value && a.start==b.start && a.end==b.end && (!a.terminal || EqualRect(&a.caret,&b.caret))));
}
static wchar_t *copy(const std::wstring& value) {
    auto size=(value.size()+1)*sizeof(wchar_t);
    auto result=static_cast<wchar_t*>(CoTaskMemAlloc(size));
    if(result) memcpy(result,value.c_str(),size);
    return result;
}

extern "C" {
Focus *ol_capture(wchar_t **selected) {
    Focus f;
    if(!capture(f)) return nullptr;
    *selected=copy(f.value.substr(f.start,f.end-f.start));
    if(!*selected) return nullptr;
    return new Focus(f);
}
void ol_release(Focus *f) { delete f; }
Focus *ol_continuation(Focus *f) {
    Focus next;
    if(f->terminal || !capture(next) || !same(*f,next) || next.start!=next.end || next.end!=f->editedEnd) return nullptr;
    return new Focus(next);
}
wchar_t *ol_scene(Focus *f,bool *terminal) {
    Focus current;
    if (!capture(current) || !same(*f,current)) return nullptr;
    *terminal=f->terminal;
    return copy(f->app.substr(f->app.find_last_of(L'\\')+1));
}
void *ol_icon(Focus *f,size_t *length){
    Focus current;
    if(!capture(current) || !same(*f,current))return nullptr;
    HICON icon=nullptr;
    if (!ExtractIconExW(f->app.c_str(),0,&icon,nullptr,1) || !icon) return nullptr;
    HDC dc=CreateCompatibleDC(nullptr);
    BITMAPINFO info{};
    auto &header=info.bmiHeader;
    header.biSize=sizeof(header);
    header.biWidth=32;header.biHeight=-32;header.biPlanes=1;header.biBitCount=32;
    void *pixels=nullptr;
    auto bitmap=CreateDIBSection(dc,&info,DIB_RGB_COLORS,&pixels,nullptr,0);
    void *output=nullptr;
    if(dc && bitmap && pixels) {
        auto old=SelectObject(dc,bitmap);
        memset(pixels,0,4096);
        if (DrawIconEx(dc,0,0,icon,32,32,0,nullptr,DI_NORMAL)){
            output=CoTaskMemAlloc(4096);
            if(output){memcpy(output,pixels,4096);*length=4096;}
        }
        SelectObject(dc,old);
    }
    if(bitmap)DeleteObject(bitmap);
    if(dc)DeleteDC(dc);
    DestroyIcon(icon);
    return output;
}

wchar_t *ol_observed(Focus *f){
    Focus current;
    if(!capture(current)||!same(*f,current,false))return nullptr;
    auto head=f->value.substr(0,f->editedStart);
    auto tail=f->value.substr(f->editedEnd);
    auto &text=current.value;
    if(text.size()<head.size()+tail.size() || text.compare(0,head.size(),head) || text.compare(text.size()-tail.size(),tail.size(),tail))return nullptr;
    return copy(text.substr(head.size(),text.size()-head.size()-tail.size()));
}
bool ol_copy(const wchar_t *text){
    auto size=(wcslen(text)+1)*sizeof(wchar_t);
    auto data=GlobalAlloc(GMEM_MOVEABLE,size);
    if(!data)return false;
    auto local=GlobalLock(data);
    if(!local){GlobalFree(data);return false;}
    memcpy(local,text,size);
    GlobalUnlock(data);
    // A message-only owner avoids destroying the clipboard with a null owner.
    auto owner=CreateWindowExW(0,L"STATIC",nullptr,0,0,0,0,0,HWND_MESSAGE,nullptr,nullptr,nullptr);
    bool ok=false;
    if(owner && OpenClipboard(owner)){
        ok=EmptyClipboard() && SetClipboardData(CF_UNICODETEXT,data)!=nullptr;
        CloseClipboard();
    }
    if(owner)DestroyWindow(owner);
    if(!ok)GlobalFree(data);
    return ok;
}

int ol_replace(Focus *f,const wchar_t *replacement,Focus **next) {
    Focus current;
    if(!capture(current)||!same(*f,current)) return 0;
    if(f->terminal){
        if(!ol_copy(replacement))return -1;
        if(!capture(current)||!same(*f,current)) return 0;
        // Address the captured console window instead of injecting global keystrokes.
        return PostMessageW(f->control,WM_PASTE,0,0) ? -2 : -1;
    }
    if(GetWindowLongW(f->control,GWL_STYLE)&ES_READONLY)return -1;
    DWORD_PTR result=0;
    if(f->editedStart!=f->start || f->editedEnd!=f->end){
        if(!message(f->control,EM_SETSEL,f->editedStart,f->editedEnd,result))return -2;
        if(!capture(current)||!same(*f,current,false)||f->value!=current.value||current.start!=f->editedStart||current.end!=f->editedEnd)return 0;
    }
    if(!message(f->control,EM_REPLACESEL,TRUE,LPARAM(replacement),result))return -2;
    auto expected=f->value;
    expected.replace(f->editedStart,f->editedEnd-f->editedStart,replacement);
    Focus after;
    if(!capture(after)||!same(*f,after,false)||after.value!=expected)return -2;
    after.editedStart=f->editedStart;
    after.editedEnd=f->editedStart+static_cast<DWORD>(wcslen(replacement));
    *next=new Focus(after);
    return 1;
}
}
