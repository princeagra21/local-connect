// Standalone test only. No input reaches SendInput or any desktop window.
// Compile the actual viewer and input adapter against an in-memory destination.
#define NOMINMAX
#define UNICODE
#define _UNICODE
#include <windows.h>
#include <cstdio>
#include <cstdlib>
#include <string>

static HWND testFocus = nullptr;
static INPUT output{};
static unsigned emitted = 0;
static bool available = true;
static HWND fixtureFocus() { return testFocus; }
static UINT fixtureInput(UINT count, INPUT *in, int size)
{
    if (count != 1 || size != sizeof(INPUT) || in->type != INPUT_KEYBOARD)
        return 0;
    output = in[0];
    ++emitted;
    return 1;
}

#define GetForegroundWindow fixtureFocus
#define SendInput fixtureInput
#include "../../crates/platform-windows/src/window.cpp"
#undef SendInput
#undef GetForegroundWindow
extern "C" bool lc_unlocked() { return available; }

#define CHECK(test) do { if (!(test)) { std::fprintf(stderr, "FAIL at line %d  %s\n", __LINE__, #test); return 1; } } while (0)

int main()
{
    // Surface creates the viewer hidden. Never show, activate or pump it.
    Surface viewer(false, L"Input unit test");
    CHECK(viewer.hwnd && !IsWindowVisible(viewer.hwnd));
    viewer.rev = 7;
    BYTE state[256]{};
    std::wstring typed;
    HKL layout = GetKeyboardLayout(0);
    auto key = [&](int vk, bool up = false, bool extended = false) {
        testFocus = viewer.hwnd;
        auto scan = MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC, layout);
        auto bits = 1u | (scan << 16) | (extended ? 1u << 24 : 0u) | (up ? 3u << 30 : 0u);
        viewer.message(up ? WM_KEYUP : WM_KEYDOWN, vk, bits);
        if (viewer.queue.size() != 1) return false;
        auto e = viewer.queue.front();
        viewer.queue.pop_front();
        if (e.revision != viewer.rev || e.kind != 4 || e.data != vk) return false;
        testFocus = nullptr;
        auto before = emitted;
        if (!lc_inject(&e, false) || emitted != before + 1) return false;
        auto packet = output.ki;
        auto flags = (up ? KEYEVENTF_KEYUP : 0) | (extended ? KEYEVENTF_EXTENDEDKEY : 0);
        if (packet.wVk != vk || packet.dwFlags != DWORD(flags)) return false;
        state[packet.wVk] = up ? 0 : 0x80;
        if (!up && !state[VK_CONTROL] && vk >= '0' && vk <= 'Z')
        {
            wchar_t buf[8]{};
            // Use a private keyboard state. Flag 4 leaves the layout state alone.
            int n = ToUnicodeEx(packet.wVk, scan, state, buf, 8, 4, layout);
            if (n != 1) return false;
            typed += buf[0];
        }
        return true;
    };
    auto tap = [&](int vk, bool ext = false) { return key(vk, false, ext) && key(vk, true, ext); };

    CHECK(tap('X') && tap('N') && tap('F'));
    CHECK(key(VK_SHIFT) && tap('L') && tap('C') && key(VK_SHIFT, true));
    CHECK(tap('0') && tap('1') && tap('2'));
    // This fixture expects a Latin keyboard layout with unshifted digits.
    CHECK(typed == L"xnfLC012");
    std::puts("PASS  Windows virtual keys and local layout conversion  xnfLC012");

    CHECK(key(VK_CONTROL) && tap('C') && tap('V') && key(VK_CONTROL, true));
    CHECK(tap(VK_LEFT, true) && tap(VK_F8));
    for (auto value : state) CHECK(!value);
    std::puts("PASS  Ctrl+C, Ctrl+V, extended left arrow, F8 and key-up flags");

    // An unfocused viewer must ignore ordinary keystrokes.
    viewer.message(WM_KEYDOWN, 'Z', 1);
    CHECK(viewer.queue.empty());
    testFocus = viewer.hwnd;
    viewer.message(WM_KEYDOWN, VK_SHIFT, 1);
    viewer.message(WM_KILLFOCUS, 0, 0);
    CHECK(viewer.queue.size() == 1 && viewer.queue.front().kind == 5);
    Event e{4, 0, 0, 'L', 0, viewer.rev};
    auto before = emitted;
    CHECK(!lc_inject(&e, false)); // Own app window.
    testFocus = nullptr;
    available = false;
    CHECK(!lc_inject(&e, false) && before == emitted);
    std::puts("PASS  Focus loss, self-target protection and locked desktop rejection");
    return 0;
}
