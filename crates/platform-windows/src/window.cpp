#include <windows.h>
#include <windowsx.h>
#include <wtsapi32.h>
#include <d2d1.h>
#include <wrl/client.h>
#include <string>
#include <deque>
#include <algorithm>
#include <cmath>
using Microsoft::WRL::ComPtr;
extern "C" bool lc_unlocked();

struct Event
{
    int kind, x, y, data, flags;
    unsigned long long revision;
};
struct Surface;
static LRESULT CALLBACK dispatch(HWND, UINT, WPARAM, LPARAM);
static const wchar_t className[] = L"LocalConnect.Surface.1";
struct Surface
{
    HWND hwnd = nullptr;
    bool host = false, closed = false, full = false, bar = true, escapeChord = false, drag = false;
    int w = 0, h = 0;
    float scale = 1;
    UINT64 rev = 0;
    ULONGLONG until = 0;
    RECT img{}, stop{}, toggle{}, normal{}, cancel{};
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
    int headerHeight()
    {
        return px(host ? 54 : 48);
    }
    int panelHeight()
    {
        // The transfer row belongs below the header on both surfaces.
        return headerHeight() + (info.empty() ? 0 : px(36));
    }
    void dpi()
    {
        scale = float(GetDpiForWindow(hwnd)) / 96.0f;
        if (font)
            DeleteObject(font);
        font = CreateFontW(-px(14), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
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
        int width = std::min(sw, px(host ? 550 : 1100)), height = std::min(sh, px(host ? 54 : 740));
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
            title += L" is controlling this computer";
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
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
    void fullscreen()
    {
        full = !full;
        if (full)
        {
            GetWindowRect(hwnd, &normal);
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP | WS_VISIBLE);
            SetWindowPos(hwnd, HWND_TOP, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN),
                         SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        else
        {
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_OVERLAPPEDWINDOW | WS_VISIBLE);
            SetWindowPos(hwnd, HWND_NOTOPMOST, normal.left, normal.top, normal.right - normal.left,
                         normal.bottom - normal.top, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        showBar();
    }
    void showBar()
    {
        until = GetTickCount64() + 5000;
        bar = true;
        InvalidateRect(hwnd, nullptr, FALSE);
    }
    bool pointerOnBar()
    {
        POINT p{};
        RECT area{};
        if (GetForegroundWindow() != hwnd || !GetCursorPos(&p) || !ScreenToClient(hwnd, &p) ||
            !GetClientRect(hwnd, &area))
            return false;
        area.bottom = px(48);
        return PtInRect(&area, p);
    }
    void layout()
    {
        RECT r{};
        GetClientRect(hwnd, &r);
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
        layout();
        if (!host && target && bitmap)
        {
            target->BeginDraw();
            target->Clear(D2D1::ColorF(0x090d15));
            target->DrawBitmap(bitmap.Get(),
                               D2D1::RectF(float(img.left), float(img.top), float(img.right), float(img.bottom)));
            if (FAILED(target->EndDraw()))
            {
                bitmap.Reset();
                target.Reset();
            }
        }
        if (host || bar || !info.empty())
        {
            auto fill = [&](RECT rect, COLORREF color) {
                HBRUSH b = CreateSolidBrush(color);
                FillRect(dc, &rect, b);
                DeleteObject(b);
            };
            auto old = SelectObject(dc, font);
            SetTextColor(dc, RGB(255, 255, 255));
            SetBkMode(dc, TRANSPARENT);
            auto text = [&](RECT rect, const wchar_t *value, UINT align) {
                DrawTextW(dc, value, -1, &rect, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | align);
            };
            int height = headerHeight();
            RECT header = {0, 0, r.right, height};
            fill(header, RGB(22, 36, 58));
            bool compact = r.right < px(750);
            stop = {r.right - px(host ? 82 : (compact ? 108 : 236)), px(7), r.right - px(8), height - px(7)};
            fill(stop, RGB(185, 35, 60));
            text(stop, host ? L"Stop" : (compact ? L"Disconnect" : L"Disconnect   Ctrl+Alt+Shift+Q"), DT_CENTER);
            int boundary = stop.left;
            if (!host)
            {
                toggle = {stop.left - px(compact ? 110 : 248), px(7), stop.left - px(8), height - px(7)};
                fill(toggle, RGB(45, 65, 99));
                text(toggle,
                     compact ? L"Window" : (full ? L"Window   Ctrl+Alt+Shift+F" : L"Full screen   Ctrl+Alt+Shift+F"),
                     DT_CENTER);
                boundary = toggle.left;
            }
            RECT left = {px(14), 0, boundary - px(6), height};
            text(left, title.c_str(), DT_LEFT);
            if (!info.empty())
            {
                RECT line = {0, height, r.right, panelHeight()};
                fill(line, RGB(36, 70, 112));
                cancel = {r.right - px(90), height, r.right, line.bottom};
                if (info[0] == L'%')
                {
                    text(cancel, L"Cancel", DT_CENTER);
                    line.right = cancel.left;
                }
                text(line, info.c_str() + (info[0] == L'%'), DT_CENTER);
            }
            SelectObject(dc, old);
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
        drag = false;
        ReleaseCapture();
        push({5, 0, 0, 0, 0, rev});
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
        case WM_DPICHANGED:
            dpi();
            break;
        case WM_GETMINMAXINFO:
            if (!host)
            {
                auto mm = reinterpret_cast<MINMAXINFO *>(arg);
                mm->ptMinTrackSize = {px(340), px(220)};
            }
            return 0;
        case WM_SIZE:
            if (target && LOWORD(arg) && HIWORD(arg))
                target->Resize(D2D1::SizeU(LOWORD(arg), HIWORD(arg)));
            layout();
            return 0;
        case WM_KILLFOCUS:
            if (!host)
                release();
            return 0;
        case WM_SETFOCUS:
            if (!host)
                showBar();
            return 0;
        case WM_SETCURSOR:
            if (!host && LOWORD(arg) == HTCLIENT)
            {
                POINT p;
                GetCursorPos(&p);
                ScreenToClient(hwnd, &p);
                if (PtInRect(&img, p) && p.y >= ((bar || !info.empty()) ? panelHeight() : px(3)))
                {
                    SetCursor(nullptr);
                    return TRUE;
                }
            }
            break;
        case WM_SYSKEYUP:
        case WM_KEYUP:
        case WM_KEYDOWN:
        case WM_SYSKEYDOWN: {
            if (host || GetForegroundWindow() != hwnd)
                return 0;
            bool up = (m == WM_SYSKEYUP || m == WM_KEYUP);
            if (!up && (key == 'Q' || key == 'F') && (GetKeyState(VK_CONTROL) & 0x8000) &&
                (GetKeyState(VK_SHIFT) & 0x8000) && (GetKeyState(VK_MENU) & 0x8000))
            {
                if (!(arg & (1 << 30)))
                {
                    release();
                    if (key == 'Q')
                        closed = true;
                    else
                        fullscreen();
                }
                escapeChord = true;
                return 0;
            }
            if (escapeChord && up && (key == 'Q' || key == 'F'))
            {
                escapeChord = false;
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
            if (m == WM_MOUSEMOVE && !host && (p.y <= px(3) || (bar && p.y < px(48))) && !drag)
                showBar();
            if ((host || bar || !info.empty()) && !drag && p.y < panelHeight())
            {
                if (m == WM_LBUTTONDOWN)
                {
                    if (PtInRect(&stop, p))
                        closed = true;
                    if (!host && PtInRect(&toggle, p))
                    {
                        release();
                        fullscreen();
                    }
                    if (!info.empty() && info[0] == L'%' && PtInRect(&cancel, p))
                        push({6});
                }
                return 0;
            }
            if (host || GetForegroundWindow() != hwnd || (!drag && !PtInRect(&img, p)))
                return 0;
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
    {
        RECT r;
        GetWindowRect(s->hwnd, &r);
        SetWindowPos(s->hwnd, HWND_TOPMOST, 0, 0, r.right - r.left, s->panelHeight(),
                     SWP_NOACTIVATE | SWP_NOMOVE);
    }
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
    if (!s->host && focus)
    {
        ShowWindow(s->hwnd, SW_RESTORE);
        SetForegroundWindow(s->hwnd);
    }
    if (s->bar && !s->host && GetTickCount64() > s->until)
    {
        if (s->pointerOnBar())
            s->until = GetTickCount64() + 500;
        else
        {
            s->bar = false;
            InvalidateRect(s->hwnd, nullptr, FALSE);
        }
    }
    if (s->queue.empty())
        return 0;
    *e = s->queue.front();
    s->queue.pop_front();
    return 1;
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
        POINT p{MulDiv(e->x, GetSystemMetrics(SM_CXSCREEN) - 1, 65535),
                MulDiv(e->y, GetSystemMetrics(SM_CYSCREEN) - 1, 65535)};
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
