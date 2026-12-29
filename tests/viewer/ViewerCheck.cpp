// Compile from a Visual Studio x64 developer prompt. No host, screen capture,
// OS input injection, real clipboard, accounts or network access are involved.
#include <cassert>
#include <cstdio>
#include <vector>
#include "../../crates/platform-windows/src/window.cpp"
static bool fixtureUnlocked = false;
extern "C" bool lc_unlocked() { return fixtureUnlocked; }

static POINT center(RECT rect)
{
    return {(rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2};
}

static void checkBadge(float scale)
{
    HostBadge b;
    RECT desktop{-1920, -240, 0, 840};
    b.place(desktop, scale, true, false, false);
    assert(b.chip.right == b.px(148) && b.chip.bottom == b.px(34));
    assert(b.hit(center(b.chip)) == HostBadge::Grip && b.hit(center(b.stop)) == HostBadge::Stop);
    for (POINT p : {POINT{-3000, -600}, POINT{-1100, 40}, POINT{400, 1900}})
    {
        b.anchor = p;
        b.place(desktop, scale, false, false, false);
        POINT start = b.anchor;
        auto check = [&]() {
            assert(b.bounds.left >= desktop.left && b.bounds.top >= desktop.top);
            assert(b.bounds.right <= desktop.right && b.bounds.bottom <= desktop.bottom);
            assert(b.bounds.left + b.chip.left == start.x && b.bounds.top + b.chip.top == start.y);
            assert(b.hit(center(b.stop)) == HostBadge::Stop);
        };
        check();
        b.place(desktop, scale, false, true, true);
        check();
        assert(b.hit(center(b.cancel)) == HostBadge::Cancel);
        b.place(desktop, scale, false, true, false);
        check();
        assert(IsRectEmpty(&b.cancel));
        b.place(desktop, scale, false, false, false);
        check();
    }
}
static void checkHostWindow()
{
    // Build a hidden window, with no active session or real mouse input.
    Surface s(false, L"Test");
    assert(s.hwnd && !IsWindowVisible(s.hwnd));
    SetWindowLongPtrW(s.hwnd, GWL_STYLE, WS_POPUP);
    s.host = true;
    s.dpi();
    s.positionHost(true);
    auto &b = s.badge;
    auto grip = center(b.chip);
    s.hostMouse(WM_LBUTTONDOWN, grip);
    assert(b.local && !b.remote && !s.closed);
    POINT dest{GetSystemMetrics(SM_CXSCREEN) / 2, GetSystemMetrics(SM_CYSCREEN) / 2};
    POINT client = dest;
    assert(ScreenToClient(s.hwnd, &client));
    s.hostMouse(WM_LBUTTONUP, client);
    assert(!b.local && !s.closed && b.anchor.x == dest.x - grip.x && b.anchor.y == dest.y - grip.y);
    auto moved = b.bounds;
    s.message(WM_MOUSEHOVER, 0, MAKELPARAM(grip.x, grip.y));
    assert(b.detail && !IsRectEmpty(&b.note));
    s.message(WM_MOUSELEAVE, 0, 0);
    assert(!b.detail && EqualRect(&moved, &b.bounds));
    lc_note(&s, L"%Copying files   46%");
    s.hostMouse(WM_LBUTTONDOWN, center(b.cancel));
    assert(s.queue.size() == 1 && s.queue.front().kind == 6 && !s.closed);
    lc_note(&s, L"Files ready. Paste in Explorer.");
    lc_note(&s, L"");
    assert(EqualRect(&moved, &b.bounds));
    b.begin(center(b.chip), true);
    Event motion{1, 65535, 0}, up{2, 65535, 0, 1, 1};
    assert(!lc_badge_drag(&s, &motion, true) && !b.remote);
    fixtureUnlocked = true;
    b.begin(center(b.chip), true);
    assert(lc_badge_drag(&s, &motion, true) && b.remote);
    assert(lc_badge_drag(&s, &up, true) && !b.remote && !s.closed);
    assert(b.bounds.right <= GetSystemMetrics(SM_CXSCREEN) && b.bounds.top >= 0);
    b.begin(center(b.chip), true);
    lc_badge_drag(&s, nullptr, false);
    assert(!b.remote);
    fixtureUnlocked = false;
    s.hostMouse(WM_LBUTTONDOWN, center(b.stop));
    assert(s.closed && !IsWindowVisible(s.hwnd));
    puts("PASS compact host, local and viewer drag, edge clamping, progress, Cancel and Stop");
}
static void checkControls(float scale)
{
    ViewerControls c;
    int width = int(720 * scale), height = int(480 * scale);
    c.layout(width, height, scale, L"");
    for (int x = 0; x < width; ++x)
    {
        auto hit = c.hit({x, 0});
        assert(hit == ViewerControls::None && !c.move(hit, 1000 + x));
    }
    POINT arrow = center(c.arrow);
    assert(c.hit(arrow) == ViewerControls::Arrow);
    assert(c.move(c.hit(arrow), 1000));
    assert(!c.tick(1180) && !c.open);
    assert(c.tick(1220) && c.open);
    assert(!c.tick(1230));
    for (int i = 0; i < 3; ++i)
        assert(c.hit(center(c.rows[i])) == ViewerControls::Minimize + i);
    c.move(ViewerControls::None, 1300);
    assert(!c.tick(1500));
    c.move(ViewerControls::Window, 1500);
    assert(!c.tick(1600) && c.open);
    c.move(ViewerControls::None, 1600);
    assert(c.tick(1900) && !c.open);
    assert(c.hit(center(c.rows[0])) == ViewerControls::None);
    c.layout(width, height, scale, L"%Copying files   25%");
    assert(c.hit(center(c.cancel)) == ViewerControls::Cancel);
    c.toggle();
    for (int h : {180, 220, 247, 310, 480})
    {
        c.layout(int(324 * scale), int(h * scale), scale, L"%Copying files   55%");
        assert(c.panel.bottom < c.notice.top);
        assert(c.hit(center(c.rows[2])) == ViewerControls::Disconnect);
        assert(c.hit(center(c.cancel)) == ViewerControls::Cancel);
    }
    c.dismiss();
    c.layout(width, height, scale, L"Transfer cancelled");
    assert(c.hit(center(c.notice)) == ViewerControls::Notice);

    // Render into a memory DIB to catch graphics initialization or paint failures.
    ComPtr<ID2D1Factory> factory;
    ComPtr<ID2D1DCRenderTarget> target;
    assert(SUCCEEDED(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, factory.GetAddressOf())));
    auto props = D2D1::RenderTargetProperties(D2D1_RENDER_TARGET_TYPE_DEFAULT,
        D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_IGNORE), 96, 96);
    assert(SUCCEEDED(factory->CreateDCRenderTarget(&props, &target)));
    HDC dc = CreateCompatibleDC(nullptr);
    BITMAPINFO bi{};
    bi.bmiHeader = {sizeof(BITMAPINFOHEADER), width, -height, 1, 32, BI_RGB};
    void *pixels = nullptr;
    auto image = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &pixels, nullptr, 0);
    assert(image && pixels);
    auto old = SelectObject(dc, image);
    RECT area = {0, 0, width, height};
    assert(SUCCEEDED(target->BindDC(dc, &area)) && c.prepare(target.Get()));
    c.layout(width, height, scale, L"");
    for (int frame = 0; frame < 3; ++frame)
    {
        if (frame)
            c.toggle();
        target->BeginDraw();
        target->Clear(D2D1::ColorF(0xdce8fc));
        c.paint(target.Get(), L"Studio PC", L"", true);
        assert(SUCCEEDED(target->EndDraw()));
        assert(GetPixel(dc, width / 2, 1) == RGB(220, 232, 252));
        assert(GetPixel(dc, arrow.x, arrow.y) != RGB(220, 232, 252));
        POINT row = center(c.rows[1]);
        assert((GetPixel(dc, row.x, row.y) != RGB(220, 232, 252)) == c.open);
    }
    SelectObject(dc, old);
    DeleteObject(image);
    DeleteDC(dc);
}

int main()
{
    for (float scale : {1.f, 1.25f, 1.5f, 2.f})
    {
        checkBadge(scale);
        checkControls(scale);
    }
    checkHostWindow();
    puts("PASS top edge, dwell, menu, cancel and Direct2D redraw at 4 DPI settings");
    for (BYTE i = 1; i <= 14; ++i)
    {
        CURSORINFO cursor{sizeof(cursor), CURSOR_SHOWING, systemPointer(i)};
        assert(pointerShape(cursor) != 0);
        cursor.flags = 0;
        assert(!pointerShape(cursor));
    }
    assert(!systemPointer(0) && !systemPointer(255));
    puts("PASS native pointer mapping and hidden pointer");

    // Keep the fixture off screen. Dispatch only into this test's own viewer.
    Surface s(false, L"Test");
    assert(s.hwnd && !s.closed);
    SetWindowPos(s.hwnd, nullptr, -12000, -12000, 800, 600, SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
    RECT area{};
    GetClientRect(s.hwnd, &area);
    s.w = area.right;
    s.h = area.bottom;
    std::vector<BYTE> pixels(s.w * s.h * 4, 160);
    assert(s.update(pixels.data(), s.w, s.h, 123));
    s.layout();
    ValidateRect(s.hwnd, nullptr);
    for (int i = 0; i < s.w; ++i)
        s.viewerMouse(WM_MOUSEMOVE, 0, {i, 0}, false);
    assert(!s.controls.open && !GetUpdateRect(s.hwnd, nullptr, FALSE));
    assert(s.queue.size() == 1 && s.queue.front().x == 65535 && s.queue.front().y == 0);
    s.queue.clear();
    auto arrow = center(s.controls.arrow);
    s.viewerMouse(WM_LBUTTONDOWN, 0, {100, 100}, false);
    s.viewerMouse(WM_MOUSEMOVE, 0, arrow, false);
    s.viewerMouse(WM_LBUTTONUP, 0, arrow, false);
    assert(!s.controls.open && !s.drag && s.queue.size() == 3 && s.queue.back().flags == 1);
    s.queue.clear();
    auto click = [&](RECT button) {
        s.viewerMouse(WM_LBUTTONDOWN, 0, center(button), false);
        s.viewerMouse(WM_LBUTTONUP, 0, center(button), false);
    };
    click(s.controls.arrow);
    assert(s.controls.open && s.queue.empty());
    s.viewerMouse(WM_LBUTTONDOWN, 0, center(s.controls.rows[0]), false);
    assert(lc_minimized(&s) && !s.closed && !s.controls.open);
    assert(s.queue.size() == 1 && s.queue.front().kind == 5);
    s.queue.clear();
    ShowWindow(s.hwnd, SW_SHOWNOACTIVATE);
    assert(!lc_minimized(&s) && !s.closed);
    assert(s.update(pixels.data(), s.w, s.h, 124));
    lc_note(&s, L"%Copying files   55%");
    click(s.controls.cancel);
    assert(s.queue.size() == 1 && s.queue.front().kind == 6);
    s.queue.clear();
    click(s.controls.arrow);
    click(s.controls.rows[2]);
    assert(s.closed && s.queue.empty());
    puts("PASS real HWND top edge, drag, minimize, restore, input release, transfer and disconnect");
}
