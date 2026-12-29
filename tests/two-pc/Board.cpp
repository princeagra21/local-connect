// Standalone interactive test target. No hooks, network, automation, or input injection.
// Put LC-012-sample.bin (00..ff repeated 4096 times) next to this executable.
// Name the copy for the host LC-Board-Host.exe to place it on the right.
#define UNICODE
#define NOMINMAX
#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>
#include <mmsystem.h>
#include <algorithm>
#include <string>
#include <memory>
#include <cstring>
#include <cstdio>
#pragma comment(lib,"user32")
#pragma comment(lib,"gdi32")
#pragma comment(lib,"shell32")
#pragma comment(lib,"winmm")

const wchar_t *sample = L"LC-012-sample.bin";
bool host=false, wide=false;
std::wstring folder;
HWND counter, status, field, expand;
HWND keyButton;
bool armed = false;
int clicks = 0, wheel = 0;
ULONGLONG start;
constexpr int MB = 1024*1024;
const wchar_t *message(bool fromHost) { return fromHost ? L"PC 012 \u0928\u092e\u0938\u094d\u0924\u0947" : L"VM 012 \u0928\u092e\u0938\u094d\u0924\u0947"; }
bool copySample(HWND w, bool file) {
    const auto name=folder+sample;
    if (file && GetFileAttributesW(name.c_str())==INVALID_FILE_ATTRIBUTES) return false;
    const auto text=file ? name.c_str() : message(host);
    size_t size=(wcslen(text)+1)*sizeof(wchar_t);
    auto data=GlobalAlloc(GMEM_MOVEABLE|GMEM_ZEROINIT,size+(file?sizeof(DROPFILES)+2:0));
    if(!data) return false;
    auto p=static_cast<BYTE*>(GlobalLock(data));
    if(!p) { GlobalFree(data);return false; }
    if(file) {
        DROPFILES d{};
        d.pFiles=sizeof(DROPFILES);
        d.fWide=TRUE;
        memcpy(p,&d,sizeof d);
        p+=sizeof d;
    }
    memcpy(p,text,size);
    GlobalUnlock(data);
    if(OpenClipboard(w)){
        if(EmptyClipboard() && SetClipboardData(file?CF_HDROP:CF_UNICODETEXT,data)) data=nullptr;
        CloseClipboard();
    }
    if(data) GlobalFree(data);
    return data==nullptr;
}
std::wstring verify(HWND w) {
    if(!OpenClipboard(w)) return L"Clipboard busy";
    // Never display or process unrelated clipboard content. Accept only a
    // Local Connect publication with the exact known synthetic fixture.
    std::wstring result=L"No Local Connect marker";
    std::wstring path;
    if(IsClipboardFormatAvailable(RegisterClipboardFormatW(L"LocalConnect.Private.v1"))) {
        result=L"Fixture mismatch";
        if(IsClipboardFormatAvailable(CF_HDROP)){
            auto h=static_cast<HDROP>(GetClipboardData(CF_HDROP));
            wchar_t name[MAX_PATH]{};
            if(h && DragQueryFileW(h,0xffffffff,nullptr,0)==1 && DragQueryFileW(h,0,name,MAX_PATH)) {
                std::wstring candidate=name;
                wchar_t local[MAX_PATH]{};
                if(SUCCEEDED(SHGetFolderPathW(w,CSIDL_LOCAL_APPDATA,nullptr,0,local))){
                    std::wstring root=std::wstring(local)+L"\\com.localconnect.desktop.portable\\copy-";
                    if(candidate.rfind(root,0)==0 && candidate.find(L"..")==std::wstring::npos &&
                       candidate.substr(candidate.find_last_of(L'\\')+1)==sample) path=candidate;
                }
            }
        } else if(IsClipboardFormatAvailable(CF_UNICODETEXT)) {
            auto h=GetClipboardData(CF_UNICODETEXT);
            auto expected=message(!host);
            size_t n=(wcslen(expected)+1)*sizeof(wchar_t);
            if(h && GlobalSize(h)>=n){
                auto p=GlobalLock(h);
                if(p && !memcmp(p,expected,n)) result=L"PASS   Unicode via Local Connect";
                if(p) GlobalUnlock(h);
            }
        }
    }
    CloseClipboard();
    if(!path.empty()) {
        auto f=CreateFileW(path.c_str(),GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL|FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
        if(f!=INVALID_HANDLE_VALUE){
            DWORD n=0;
            auto buf=std::make_unique<BYTE[]>(MB);
            bool good=GetFileSize(f,nullptr)==MB && ReadFile(f,buf.get(),MB,&n,nullptr) && n==MB;
            CloseHandle(f);
            for(int i=0;good && i<MB;++i) good=buf[i]==BYTE(i);
            if(good) result=L"PASS   1 MiB via Local Connect";
        }
    }
    return result;
}
void updateCount(){
    auto s=std::to_wstring(clicks)+L" clicks     wheel "+std::to_wstring(wheel);
    SetWindowTextW(counter,s.c_str());
}
// A nested console normally forwards keystrokes back into itself. A single
// app shortcut lets the operator use the guest's on-screen keyboard to test
// F8 and verify delivery after giving the host board focus. No keyboard hooks.
void finishKeyTest(HWND w,const wchar_t *label){
    if(armed) UnregisterHotKey(w,8);
    armed=false;
    KillTimer(w,2);
    SetWindowTextW(keyButton,label);
}
void place(HWND w) {
    int sw=GetSystemMetrics(SM_CXSCREEN), sh=GetSystemMetrics(SM_CYSCREEN);
    SetWindowPos(w,host?HWND_TOPMOST:HWND_NOTOPMOST,wide?0:(host?sw-366:125),wide?96:258,
                 wide?sw:352,wide?sh-96:470,SWP_SHOWWINDOW);
    SetWindowTextW(expand,wide?L"Compact":L"Wide motion");
}
LRESULT CALLBACK handler(HWND w,UINT m,WPARAM wp,LPARAM lp) {
    if(m==WM_CREATE){
        auto item=[&](const wchar_t *type,const wchar_t *label,int id,int x,int y,int width,int flags=0){
            auto child=CreateWindowExW(0,type,label,WS_VISIBLE|WS_CHILD|flags,x,y,width,32,w,(HMENU)(INT_PTR)id,GetModuleHandleW(nullptr),nullptr);
            SendMessageW(child,WM_SETFONT,(WPARAM)GetStockObject(DEFAULT_GUI_FONT),TRUE);
            return child;
        };
        item(L"BUTTON",L"Test click",1,14,12,142);
        counter=item(L"STATIC",L"",0,168,12,150,SS_CENTERIMAGE);
        updateCount();
        field=item(L"EDIT",L"",2,14,54,host?180:304,ES_AUTOHSCROLL|WS_BORDER);
        if(host) keyButton=item(L"BUTTON",L"Test F8 (60s)",8,200,54,118);
        item(L"BUTTON",L"Copy Unicode",3,14,96,142);
        item(L"BUTTON",L"Copy 1 MiB",4,170,96,148);
        item(L"BUTTON",L"Check received",5,14,136,142);
        expand=item(L"BUTTON",L"Wide motion",6,170,136,148);
        status=item(L"STATIC",L"Use only the two test samples",0,14,176,304,SS_CENTERIMAGE|SS_CENTER);
        start=GetTickCount64();
        SetTimer(w,1,16,nullptr);
        return 0;
    }
    if(m==WM_SETFOCUS && field){SetFocus(field);return 0;}
    if(m==WM_COMMAND && HIWORD(wp)==BN_CLICKED){
        switch(LOWORD(wp)){
        case 1: ++clicks;updateCount(); SetFocus(field); break;
        case 3: case 4:
            SetWindowTextW(status,copySample(w,LOWORD(wp)==4)?L"Copied test sample":L"Copy failed");
            break;
        case 5: SetWindowTextW(status,verify(w).c_str()); break;
        case 6: wide=!wide;place(w);break;
        case 8:
            if(!host) break;
            if(armed){finishKeyTest(w,L"Test F8 (60s)");break;}
            if(RegisterHotKey(w,8,MOD_NOREPEAT,VK_F8)) {
                armed=true;
                SetWindowTextW(keyButton,L"Waiting for F8");
                if(!SetTimer(w,2,60000,nullptr)) finishKeyTest(w,L"Timer failed");
            } else SetWindowTextW(keyButton,L"F8 in use");
            break;
        }
        return 0;
    }
    if(m==WM_MOUSEWHEEL){wheel+=GET_WHEEL_DELTA_WPARAM(wp);updateCount();return 0;}
    if(m==WM_HOTKEY && wp==8 && armed){finishKeyTest(w,L"PASS   F8");return 0;}
    if(m==WM_TIMER && wp==2){finishKeyTest(w,L"Timed out");return 0;}
    if(m==WM_TIMER){
        RECT r;GetClientRect(w,&r);r.top=220;InvalidateRect(w,&r,FALSE);return 0;
    }
    if(m==WM_PAINT){
        PAINTSTRUCT ps{};
        auto dc=BeginPaint(w,&ps);
        RECT rc{};GetClientRect(w,&rc);
        int width=rc.right,height=rc.bottom-220;
        if(height>0 && width>0) {
            auto mem=CreateCompatibleDC(dc);
            auto bmp=CreateCompatibleBitmap(dc,width,height);
            auto old=SelectObject(mem,bmp);
            auto box=[&](int x,int y,int sx,int sy,COLORREF c) {
                RECT r={x,y,x+sx,y+sy};auto brush=CreateSolidBrush(c);
                FillRect(mem,&r,brush);DeleteObject(brush);
            };
            auto ms=GetTickCount64()-start;
            int frame=int(ms*60/1000);
            box(0,0,width,height,RGB(16,40,68));
            for(int i=0;i<height/40+2;i++){
                int y=i*40-(frame*3)%40;
                box(18,y,width-36,27,RGB(57,86,112));
                box(24,y+6,32+(i%7)*10,14,RGB(96,145,182));
            }
            int travel=std::max(1,width-100);
            int x=abs((frame*7)%(travel*2)-travel);
            box(x,10,94,height-20,RGB(28,194,156));
            SetTextColor(mem,RGB(10,30,50));SetBkMode(mem,TRANSPARENT);
            auto s=std::to_wstring(frame);TextOutW(mem,x+12,34,s.c_str(),int(s.size()));
            BitBlt(dc,0,220,width,height,mem,0,0,SRCCOPY);
            SelectObject(mem,old);DeleteObject(bmp);DeleteDC(mem);
        }
        EndPaint(w,&ps);return 0;
    }
    if(m==WM_DESTROY){if(armed) UnregisterHotKey(w,8);PostQuitMessage(0);return 0;}
    return DefWindowProcW(w,m,wp,lp);
}
int WINAPI wWinMain(HINSTANCE instance,HINSTANCE,LPWSTR,int) {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    wchar_t exe[MAX_PATH]{};
    GetModuleFileNameW(nullptr,exe,MAX_PATH);
    auto leaf=wcsrchr(exe,L'\\');
    host=_wcsicmp(leaf?leaf+1:exe,L"LC-Board-Host.exe")==0;
    folder=std::wstring(exe).substr(0,std::wstring(exe).find_last_of(L'\\')+1);
    WNDCLASSW cls{};
    cls.hInstance=instance;cls.lpfnWndProc=handler;cls.lpszClassName=L"LocalConnectTestBoard";
    cls.hCursor=LoadCursor(nullptr,IDC_ARROW);cls.hbrBackground=(HBRUSH)(COLOR_BTNFACE+1);
    RegisterClassW(&cls);
    auto w=CreateWindowW(cls.lpszClassName,host?L"LC test board - PC":L"LC test board - VM",
              WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX|WS_CLIPCHILDREN,10,150,352,470,nullptr,nullptr,instance,nullptr);
    if(!w) return 1;
    bool timer=timeBeginPeriod(1)==TIMERR_NOERROR;
    place(w);
    MSG msg;
    while(GetMessageW(&msg,nullptr,0,0)>0){TranslateMessage(&msg);DispatchMessageW(&msg);}
    if(timer) timeEndPeriod(1);
    return 0;
}
