#include <windows.h>
#include <windowsx.h>
#include <wtsapi32.h>
#include <d2d1.h>
#include <wrl/client.h>
#include <string>
#include <deque>
#include <algorithm>
#include <cmath>
#include "viewer_controls.h"
#include "host_badge.h"
#include "pointer.h"
using Microsoft::WRL::ComPtr;
extern "C" bool lc_unlocked();

struct Event
{
    int kind, x, y, data, flags;
    unsigned long long revision;
};
static POINT screenPoint(const Event &e)
{
    return {MulDiv(e.x, GetSystemMetrics(SM_CXSCREEN) - 1, 65535),
            MulDiv(e.y, GetSystemMetrics(SM_CYSCREEN) - 1, 65535)};
}
struct Surface;
static LRESULT CALLBACK dispatch(HWND, UINT, WPARAM, LPARAM);
static const wchar_t className[] = L"LocalConnect.Surface.1";
struct Surface
{
    HWND hwnd = nullptr;
    bool host = false, closed = false, full = false, drag = false, tracking = false, localClick = false;
    WPARAM escapeChord = 0;
    BYTE pointer = 0;
    ViewerControls controls;
    HostBadge badge;
    int w = 0, h = 0;
    float scale = 1;
    UINT64 rev = 0;
    RECT img{}, normal{};
    std::wstring title, info;
    HFONT font = nullptr;
    std::deque<Event> queue;
    ComPtr<ID2D1Factory> factory;
    ComPtr<ID2D1HwndRenderTarget> target;
    ComPtr<ID2D1Bitmap> bitmap;

    int px(int n)
    {
        return int(std::round(n * scale));
    }
    void dpi()
    {
        scale = float(GetDpiForWindow(hwnd)) / 96.0f;
        if (!host)
            return;
        if (font)
            DeleteObject(font);
        font = CreateFontW(-px(13), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                           CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, L"Segoe UI");
    }
    Surface(bool incoming, const wchar_t *name) : host(incoming), title(name)
    {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        auto inst = GetModuleHandleW(nullptr);
        WNDCLASSW wc{};
        wc.lpfnWndProc = dispatch;
        wc.hInstance = inst;
        wc.lpszClassName = className;
        wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
        wc.hIcon = LoadIconW(inst, MAKEINTRESOURCEW(32512));
        RegisterClassW(&wc);
        int sw = GetSystemMetrics(SM_CXSCREEN), sh = GetSystemMetrics(SM_CYSCREEN);
        scale = float(GetDpiForSystem()) / 96.f;
        int width = std::min(sw, px(host ? HostBadge::width : 1100));
        int height = std::min(sh, px(host ? HostBadge::height : 740));
        normal = {(sw - width) / 2, (sh - height) / 2, (sw + width) / 2, (sh + height) / 2};
        hwnd = CreateWindowExW(host ? WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW : WS_EX_APPWINDOW, className,
                               (title + L" — Local Connect").c_str(), host ? WS_POPUP : WS_OVERLAPPEDWINDOW,
                               normal.left, host ? 0 : normal.top, width, height, nullptr, nullptr, inst, this);
        if (!hwnd)
            return;
        dpi();
        if (!WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION))
        {
            DestroyWindow(hwnd);
            hwnd = nullptr;
            return;
        }
        if (host)
        {
            title += L" has control";
            positionHost(true);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            UpdateWindow(hwnd);
            if (!IsWindowVisible(hwnd))
                closed = true;
        }
        else
        {
            if (FAILED(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, factory.GetAddressOf())))
                closed = true;
        }
    }
    ~Surface()
    {
        if (hwnd)
        {
            WTSUnRegisterSessionNotification(hwnd);
            DestroyWindow(hwnd);
        }
        if (font)
            DeleteObject(font);
    }
    void positionHost(bool first = false, const POINT *cursor = nullptr)
    {
        MONITORINFO monitor{sizeof(monitor)};
        if (!GetMonitorInfoW(MonitorFromPoint(cursor ? *cursor : badge.anchor, MONITOR_DEFAULTTONEAREST), &monitor))
            return;
        if (cursor)
            badge.anchor = {cursor->x - badge.grab.x, cursor->y - badge.grab.y};
        auto old = badge;
        badge.place(monitor.rcWork, scale, first, !info.empty() || badge.detail, !info.empty() && info[0] == L'%');
        const bool shape = first || !EqualRect(&old.chip, &badge.chip) || !EqualRect(&old.note, &badge.note);
        if (shape || !EqualRect(&old.bounds, &badge.bounds))
        {
            auto r = badge.bounds;
            SetWindowPos(hwnd, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE);
            if (shape)
                badge.shape(hwnd);
        }
        if (shape || !EqualRect(&old.cancel, &badge.cancel))
            InvalidateRect(hwnd, nullptr, FALSE);
    }
    void localDrag()
    {
        POINT p{};
        if (GetCapture() != hwnd || !(GetAsyncKeyState(VK_LBUTTON) & 0x8000))
        {
            badge.local = false;
            if (GetCapture() == hwnd)
                ReleaseCapture();
        }
        else if (GetCursorPos(&p))
            positionHost(false, &p);
    }
    void hostMouse(UINT m, POINT p)
    {
        auto hit = badge.hit(p);
        if (m == WM_LBUTTONDOWN)
        {
            if (hit == HostBadge::Stop)
                closed = true;
            else if (hit == HostBadge::Cancel)
                push({6});
            else if (hit == HostBadge::Grip)
            {
                badge.begin(p, false);
                SetCapture(hwnd);
                positionHost();
            }
        }
        if (m == WM_LBUTTONUP && badge.local)
        {
            if (ClientToScreen(hwnd, &p))
                positionHost(false, &p);
            badge.local = false;
            if (GetCapture() == hwnd)
                ReleaseCapture();
        }
        if (m == WM_MOUSEMOVE && !tracking && !badge.local && !badge.remote)
        {
            TRACKMOUSEEVENT event{sizeof(event), TME_LEAVE | TME_HOVER, hwnd, 650};
            tracking = TrackMouseEvent(&event) != FALSE;
        }
    }
    // Only reposition the visible badge. No synthetic clicks into Local
    // Connect, including Stop, Cancel and access prompts, are permitted.
    bool remoteDrag(const Event &e, bool canStart)
    {
        if (!host || closed)
            return false;
        if (badge.local)
            return canStart || e.kind == 1; // Local drag takes priority. Still release existing buttons.
        bool left = e.kind == 2 && e.data == 1;
        if (badge.remote)
        {
            if (!lc_unlocked())
            {
                badge.remote = false;
                return false;
            }
            if (left && e.flags == 1)
                badge.remote = false;
            if (e.kind == 1 || left)
            {
                auto p = screenPoint(e);
                positionHost(false, &p);
                return true;
            }
            return e.kind == 2 || e.kind == 3;
        }
        if (!canStart || !left || e.flags != 0)
            return false;
        auto p = screenPoint(e);
        if (WindowFromPoint(p) != hwnd || !ScreenToClient(hwnd, &p) || badge.hit(p) != HostBadge::Grip || !lc_unlocked())
            return false;
        badge.begin(p, true);
        positionHost();
        return true;
    }
    void fullscreen()
    {
        full = !full;
        if (full)
        {
            GetWindowRect(hwnd, &normal);
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP | WS_VISIBLE | WS_MINIMIZEBOX);
            SetWindowPos(hwnd, HWND_TOP, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN),
                         SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        else
        {
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_OVERLAPPEDWINDOW | WS_VISIBLE);
            SetWindowPos(hwnd, HWND_NOTOPMOST, normal.left, normal.top, normal.right - normal.left,
                         normal.bottom - normal.top, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        controls.dismiss();
        layout();
        InvalidateRect(hwnd, nullptr, FALSE);
    }
    void minimize()
    {
        controls.dismiss();
        release();
        ShowWindow(hwnd, SW_MINIMIZE);
    }
    void setPointer(POINT p)
    {
        const bool remote = drag || (PtInRect(&img, p) && controls.hit(p) == ViewerControls::None);
        HCURSOR cursor = systemPointer(remote ? pointer : 1);
        if (GetCursor() != cursor)
            SetCursor(cursor);
    }
    void refreshPointer()
    {
        POINT p{};
        if (!host && GetForegroundWindow() == hwnd && GetCursorPos(&p) &&
            WindowFromPoint(p) == hwnd && ScreenToClient(hwnd, &p))
        {
            RECT r{};
            GetClientRect(hwnd, &r);
            if (PtInRect(&r, p))
                setPointer(p);
        }
    }
    void layout()
    {
        RECT r{};
        GetClientRect(hwnd, &r);
        if (!host)
            controls.layout(r.right, r.bottom, scale, info);
        if (!w || !h || !r.right || !r.bottom)
        {
            img = {};
            return;
        }
        double ratio = std::min(double(r.right) / w, double(r.bottom) / h);
        int x = int(w * ratio), y = int(h * ratio);
        img.left = (r.right - x) / 2;
        img.top = (r.bottom - y) / 2;
        img.right = img.left + x;
        img.bottom = img.top + y;
    }
    bool update(const BYTE *pixels, int width, int height, UINT64 revision)
    {
        if (closed)
            return false;
        if (w != width || h != height)
        {
            w = width;
            h = height;
            bitmap.Reset();
            layout();
        }
        rev = revision;
        if (!target)
        {
            RECT r;
            GetClientRect(hwnd, &r);
            auto props = D2D1::RenderTargetProperties();
            props.dpiX = props.dpiY = 96.f;
            if (FAILED(factory->CreateHwndRenderTarget(
                    props,
                    D2D1::HwndRenderTargetProperties(hwnd, D2D1::SizeU(std::max(1L, r.right), std::max(1L, r.bottom)),
                                                     D2D1_PRESENT_OPTIONS_IMMEDIATELY),
                    &target)))
                return false;
        }
        if (!controls.prepare(target.Get()))
            return false;
        if (!bitmap)
        {
            auto props = D2D1::BitmapProperties(D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_IGNORE));
            if (FAILED(target->CreateBitmap(D2D1::SizeU(w, h), pixels, w * 4, &props, &bitmap)))
                return false;
        }
        else if (FAILED(bitmap->CopyFromMemory(nullptr, pixels, w * 4)))
            return false;
        if (!IsWindowVisible(hwnd))
        {
            fullscreen();
            SetForegroundWindow(hwnd);
        }
        // WM_PAINT is coalesced by Windows, including menu changes in this frame.
        InvalidateRect(hwnd, nullptr, FALSE);
        UpdateWindow(hwnd);
        return true;
    }
    void draw()
    {
        PAINTSTRUCT ps{};
        HDC dc = BeginPaint(hwnd, &ps);
        RECT r;
        GetClientRect(hwnd, &r);
        if (!host && target && bitmap && !IsIconic(hwnd))
        {
            target->BeginDraw();
            target->Clear(D2D1::ColorF(0x090d15));
            target->DrawBitmap(bitmap.Get(),
                               D2D1::RectF(float(img.left), float(img.top), float(img.right), float(img.bottom)));
            if (controls.prepare(target.Get()))
                controls.paint(target.Get(), title, info, full);
            if (FAILED(target->EndDraw()))
            {
                controls.brush.Reset();
                bitmap.Reset();
                target.Reset();
            }
        }
        if (host)
        {
            const auto &line = info.empty() ? title : info;
            HDC buffer = CreateCompatibleDC(dc);
            auto image = CreateCompatibleBitmap(dc, r.right, r.bottom);
            if (buffer && image)
            {
                auto previous = SelectObject(buffer, image);
                badge.paint(buffer, font, line);
                BitBlt(dc, 0, 0, r.right, r.bottom, buffer, 0, 0, SRCCOPY);
                SelectObject(buffer, previous);
            }
            else
                badge.paint(dc, font, line);
            if (image)
                DeleteObject(image);
            if (buffer)
                DeleteDC(buffer);
        }
        EndPaint(hwnd, &ps);
    }
    void push(Event e)
    {
        if (e.kind == 1 && !queue.empty() && queue.back().kind == 1)
            queue.back() = e;
        else if (queue.size() < 512)
            queue.push_back(e);
        else
            closed = true;
    }
    void release()
    {
        queue.clear();
        drag = localClick = false;
        if (GetCapture() == hwnd)
            ReleaseCapture();
        push({5, 0, 0, 0, 0, rev});
    }
    LRESULT viewerMouse(UINT m, WPARAM key, POINT p, bool wheel)
    {
        // Finish remote drags even when they cross the local tab.
        if (!drag)
        {
            auto hit = controls.hit(p);
            if (m == WM_MOUSEMOVE)
            {
                if (hit != ViewerControls::None && !tracking)
                {
                    TRACKMOUSEEVENT t{sizeof(t), TME_LEAVE, hwnd, 0};
                    tracking = TrackMouseEvent(&t) != FALSE;
                }
                if (controls.move(hit, GetTickCount64()))
                    InvalidateRect(hwnd, nullptr, FALSE);
            }
            if (m == WM_LBUTTONUP && localClick)
            {
                localClick = false;
                return 0;
            }
            if (m == WM_LBUTTONDOWN)
            {
                localClick = hit != ViewerControls::None;
                switch (hit)
                {
                case ViewerControls::Arrow:
                    controls.toggle();
                    InvalidateRect(hwnd, nullptr, FALSE);
                    break;
                case ViewerControls::Minimize:
                    minimize();
                    break;
                case ViewerControls::Window:
                    release();
                    fullscreen();
                    break;
                case ViewerControls::Disconnect:
                    closed = true;
                    break;
                case ViewerControls::Cancel:
                    push({6});
                    break;
                default:
                    if (hit == ViewerControls::None && controls.open && controls.dismiss())
                        InvalidateRect(hwnd, nullptr, FALSE);
                }
            }
            if (hit != ViewerControls::None || !PtInRect(&img, p))
                return 0;
        }
        int x = MulDiv(std::clamp(p.x - img.left, 0L, std::max(0L, img.right - img.left - 1)), 65535,
                       std::max(1L, img.right - img.left - 1));
        int y = MulDiv(std::clamp(p.y - img.top, 0L, std::max(0L, img.bottom - img.top - 1)), 65535,
                       std::max(1L, img.bottom - img.top - 1));
        if (wheel)
            push({3, x, y, GET_WHEEL_DELTA_WPARAM(key), int(m == WM_MOUSEHWHEEL), rev});
        else if (m == WM_MOUSEMOVE)
            push({1, x, y, 0, 0, rev});
        else
        {
            bool up = m == WM_LBUTTONUP || m == WM_RBUTTONUP || m == WM_MBUTTONUP;
            int button = (m == WM_LBUTTONUP || m == WM_LBUTTONDOWN)
                             ? 1
                             : ((m == WM_RBUTTONUP || m == WM_RBUTTONDOWN) ? 2 : 3);
            if (up)
            {
                ReleaseCapture();
                drag = false;
            }
            else
            {
                SetCapture(hwnd);
                drag = true;
            }
            push({2, x, y, button, int(up), rev});
        }
        return 0;
    }
    LRESULT message(UINT m, WPARAM key, LPARAM arg)
    {
        switch (m)
        {
        case WM_CLOSE:
        case WM_ENDSESSION:
            closed = true;
            return 0;
        case WM_WTSSESSION_CHANGE:
            if (key == WTS_SESSION_LOCK || key == WTS_CONSOLE_DISCONNECT || key == WTS_SESSION_LOGOFF ||
                key == WTS_REMOTE_DISCONNECT || key == WTS_REMOTE_CONNECT)
                closed = true;
            return 0;
        case WM_POWERBROADCAST:
            if (key == PBT_APMSUSPEND)
                closed = true;
            return TRUE;
        case WM_ERASEBKGND:
            return 1;
        case WM_PAINT:
            draw();
            return 0;
        case WM_DPICHANGED: {
            dpi();
            RECT proposed = *reinterpret_cast<RECT *>(arg);
            if (host)
            {
                badge.grab = {MulDiv(badge.grab.x, HIWORD(key), int(96 * badge.scale)),
                              MulDiv(badge.grab.y, HIWORD(key), int(96 * badge.scale))};
                positionHost();
            }
            else if (!full)
                SetWindowPos(hwnd, nullptr, proposed.left, proposed.top, proposed.right - proposed.left,
                             proposed.bottom - proposed.top, SWP_NOZORDER | SWP_NOACTIVATE);
            layout();
            InvalidateRect(hwnd, nullptr, FALSE);
            return 0;
        }
        case WM_GETMINMAXINFO:
            if (!host)
            {
                auto mm = reinterpret_cast<MINMAXINFO *>(arg);
                mm->ptMinTrackSize = {px(340), px(220)};
            }
            return 0;
        case WM_SIZE:
            if (key == SIZE_MINIMIZED)
                return 0;
            if (target && LOWORD(arg) && HIWORD(arg))
                target->Resize(D2D1::SizeU(LOWORD(arg), HIWORD(arg)));
            layout();
            InvalidateRect(hwnd, nullptr, FALSE);
            return 0;
        case WM_KILLFOCUS:
            if (!host)
            {
                release();
                escapeChord = 0;
                if (controls.dismiss())
                    InvalidateRect(hwnd, nullptr, FALSE);
            }
            return 0;
        case WM_DISPLAYCHANGE:
        case WM_SETTINGCHANGE:
            if (host && (m == WM_DISPLAYCHANGE || key == SPI_SETWORKAREA))
                positionHost();
            break;
        case WM_CAPTURECHANGED:
        case WM_CANCELMODE:
            if (host)
                badge.local = false;
            break;
        case WM_MOUSEHOVER:
            if (host && !badge.local && !badge.remote && info.empty() &&
                badge.hit({GET_X_LPARAM(arg), GET_Y_LPARAM(arg)}) == HostBadge::Grip)
            {
                badge.detail = true;
                positionHost();
            }
            return 0;
        case WM_MOUSELEAVE:
            tracking = false;
            if (host && badge.detail)
            {
                badge.detail = false;
                positionHost();
            }
            if (!host && controls.dismiss())
                InvalidateRect(hwnd, nullptr, FALSE);
            return 0;
        case WM_SETCURSOR:
            if (LOWORD(arg) == HTCLIENT)
            {
                POINT p{};
                if (GetCursorPos(&p) && ScreenToClient(hwnd, &p))
                {
                    if (host)
                    {
                        auto hit = badge.hit(p);
                        auto cursor = hit == HostBadge::Grip ? IDC_SIZEALL :
                                      hit == HostBadge::Stop || hit == HostBadge::Cancel ? IDC_HAND : IDC_ARROW;
                        SetCursor(LoadCursorW(nullptr, cursor));
                    }
                    else
                        setPointer(p);
                }
                return TRUE;
            }
            break;
        case WM_SYSKEYUP:
        case WM_KEYUP:
        case WM_KEYDOWN:
        case WM_SYSKEYDOWN: {
            if (host || GetForegroundWindow() != hwnd)
                return 0;
            bool up = (m == WM_SYSKEYUP || m == WM_KEYUP);
            if (!up && key == VK_ESCAPE && controls.open)
            {
                controls.dismiss();
                escapeChord = key;
                InvalidateRect(hwnd, nullptr, FALSE);
                return 0;
            }
            if (!up && (key == 'Q' || key == 'F' || key == 'M') && (GetKeyState(VK_CONTROL) & 0x8000) &&
                (GetKeyState(VK_SHIFT) & 0x8000) && (GetKeyState(VK_MENU) & 0x8000))
            {
                if (!(arg & (1 << 30)))
                {
                    release();
                    if (key == 'Q')
                        closed = true;
                    else if (key == 'M')
                        minimize();
                    else
                        fullscreen();
                }
                escapeChord = key;
                return 0;
            }
            if (escapeChord == key && up)
            {
                escapeChord = 0;
                return 0;
            }
            if (key == VK_F4 && (arg & (1 << 29)))
            {
                closed = true;
                return 0;
            }
            if (key >= 8 && key <= 254)
                push({4, 0, 0, int(key), int(up) | ((arg & (1 << 24)) ? 2 : 0), rev});
            return 0;
        }
        case WM_MOUSEMOVE:
        case WM_LBUTTONDOWN:
        case WM_LBUTTONUP:
        case WM_RBUTTONDOWN:
        case WM_RBUTTONUP:
        case WM_MBUTTONDOWN:
        case WM_MBUTTONUP:
        case WM_MOUSEWHEEL:
        case WM_MOUSEHWHEEL: {
            POINT p{GET_X_LPARAM(arg), GET_Y_LPARAM(arg)};
            bool wheel = m == WM_MOUSEWHEEL || m == WM_MOUSEHWHEEL;
            if (wheel)
                ScreenToClient(hwnd, &p);
            if (host)
            {
                hostMouse(m, p);
                return 0;
            }
            if (GetForegroundWindow() != hwnd || IsIconic(hwnd))
                return 0;
            return viewerMouse(m, key, p, wheel);
        }
        }
        return DefWindowProcW(hwnd, m, key, arg);
    }
};
static LRESULT CALLBACK dispatch(HWND hwnd, UINT m, WPARAM w, LPARAM l)
{
    auto s = reinterpret_cast<Surface *>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (m == WM_NCCREATE)
    {
        s = static_cast<Surface *>(reinterpret_cast<CREATESTRUCTW *>(l)->lpCreateParams);
        s->hwnd = hwnd;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, LONG_PTR(s));
    }
    return s ? s->message(m, w, l) : DefWindowProcW(hwnd, m, w, l);
}
extern "C" Surface *lc_window(bool host, const wchar_t *name)
{
    auto s = new Surface(host, name);
    if (!s->hwnd || s->closed)
    {
        delete s;
        return nullptr;
    }
    return s;
}
extern "C" bool lc_present(Surface *s, const BYTE *p, int w, int h, UINT64 rev)
{
    return s->update(p, w, h, rev);
}
extern "C" void lc_note(Surface *s, const wchar_t *text)
{
    if (s->info == text)
        return;
    s->info = text;
    if (s->host)
        s->positionHost();
    else
        s->layout();
    InvalidateRect(s->hwnd, nullptr, FALSE);
}
extern "C" int lc_pump(Surface *s, Event *e, bool focus)
{
    MSG msg;
    for (int i = 0; i < 128 && PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); i++)
        DispatchMessageW(&msg);
    if (s->closed || (s->host && (!IsWindowVisible(s->hwnd) || IsIconic(s->hwnd) ||
                                  !(GetWindowLongPtrW(s->hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST))))
        return -1;
    if (s->host && s->badge.local)
        s->localDrag();
    if (!s->host && focus)
    {
        ShowWindow(s->hwnd, SW_RESTORE);
        SetForegroundWindow(s->hwnd);
    }
    if (!s->host && s->controls.tick(GetTickCount64()))
    {
        InvalidateRect(s->hwnd, nullptr, FALSE);
        s->refreshPointer();
    }
    if (s->queue.empty())
        return 0;
    *e = s->queue.front();
    s->queue.pop_front();
    return 1;
}
extern "C" bool lc_minimized(Surface *s)
{
    return IsIconic(s->hwnd) != FALSE;
}
extern "C" bool lc_badge_drag(Surface *s, const Event *e, bool canStart)
{
    if (!e)
    {
        s->badge.remote = false;
        return false;
    }
    return s->remoteDrag(*e, canStart);
}
extern "C" void lc_pointer(Surface *s, BYTE pointer)
{
    if (pointer == s->pointer)
        return;
    s->pointer = pointer;
    s->refreshPointer();
}
extern "C" void lc_wait()
{
    MsgWaitForMultipleObjectsEx(0, nullptr, 2, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
}
extern "C" void lc_close(Surface *s)
{
    delete s;
}

static bool isLocal(HWND window)
{
    if (!window)
        return false;
    DWORD id = 0;
    GetWindowThreadProcessId(GetAncestor(window, GA_ROOT), &id);
    return id == GetCurrentProcessId();
}
extern "C" bool lc_inject(const Event *e, bool cleanup)
{
    if (!cleanup && !lc_unlocked())
        return false;
    INPUT packet[2]{};
    int count = 1;
    if (e->kind == 4)
    {
        if (!cleanup && isLocal(GetForegroundWindow()))
            return false;
        packet[0].type = INPUT_KEYBOARD;
        packet[0].ki.wVk = WORD(e->data);
        packet[0].ki.dwFlags = ((e->flags & 1) ? KEYEVENTF_KEYUP : 0) | ((e->flags & 2) ? KEYEVENTF_EXTENDEDKEY : 0);
    }
    else
    {
        POINT p = screenPoint(*e);
        if (!cleanup && isLocal(WindowFromPoint(p)))
            return false;
        // Avoid feeding a duplicate move back into a nested VM viewer.
        POINT current{};
        if (e->kind == 1 && GetCursorPos(&current) && current.x == p.x && current.y == p.y)
            return true;
        if (!cleanup)
            packet[0].mi = {e->x, e->y, 0, MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE, 0, 0};
        if (e->kind == 2)
        {
            static DWORD flags[] = {MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,     MOUSEEVENTF_RIGHTDOWN,
                                    MOUSEEVENTF_RIGHTUP,  MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP};
            if (!cleanup)
                count++;
            packet[count - 1].mi.dwFlags = flags[2 * (e->data - 1) + e->flags];
        }
        else if (e->kind == 3)
        {
            packet[1].mi.dwFlags = e->flags ? MOUSEEVENTF_HWHEEL : MOUSEEVENTF_WHEEL;
            packet[1].mi.mouseData = e->data;
            count++;
        }
    }
    return SendInput(count, packet, sizeof(INPUT)) == UINT(count);
}
