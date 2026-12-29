#pragma once
#include <windows.h>
#include <algorithm>
#include <cmath>
#include <string>

// The anchor refers to the compact badge in screen coordinates. A temporary
// notice can grow to the left or above it without moving the Stop button.
struct HostBadge
{
    enum Hit { None, Grip, Stop, Cancel, Notice };
    static constexpr int width = 148, height = 34;
    POINT anchor{}, grab{};
    RECT bounds{}, chip{}, stop{}, note{}, cancel{};
    float scale = 1;
    bool local = false, remote = false, detail = false;
    int px(int n) const { return int(std::round(n * scale)); }

    Hit hit(POINT p) const
    {
        if (PtInRect(&stop, p))
            return Stop;
        if (PtInRect(&chip, p))
            return Grip;
        if (PtInRect(&cancel, p))
            return Cancel;
        return PtInRect(&note, p) ? Notice : None;
    }
    void begin(POINT client, bool fromViewer)
    {
        grab = {client.x - chip.left, client.y - chip.top};
        remote = fromViewer;
        local = !fromViewer;
        detail = false;
    }
    void place(RECT work, float dpi, bool first, bool showNote, bool transfer)
    {
        scale = dpi;
        auto w = std::min<LONG>(px(width), work.right - work.left);
        auto h = std::min<LONG>(px(height), work.bottom - work.top);
        if (first)
            anchor = {work.right - w - px(10), work.bottom - h - px(10)};
        anchor.x = std::clamp(anchor.x, work.left, work.right - w);
        anchor.y = std::clamp(anchor.y, work.top, work.bottom - h);
        bounds = {anchor.x, anchor.y, anchor.x + w, anchor.y + h};
        chip = bounds;
        note = cancel = {};
        if (showNote && std::max(work.bottom - chip.bottom, chip.top - work.top) >= h + px(4))
        {
            auto nw = std::min<LONG>(px(310), work.right - work.left);
            auto x = std::clamp(anchor.x, work.left, work.right - nw);
            auto y = chip.bottom + px(4);
            if (y + h > work.bottom)
                y = chip.top - px(4) - h;
            note = {x, y, x + nw, y + h};
            UnionRect(&bounds, &chip, &note);
            OffsetRect(&note, -bounds.left, -bounds.top);
            if (transfer)
                cancel = {note.right - px(68), note.top, note.right, note.bottom};
        }
        OffsetRect(&chip, -bounds.left, -bounds.top);
        stop = {chip.right - px(54), chip.top + px(4), chip.right - px(4), chip.bottom - px(4)};
    }
    void shape(HWND hwnd) const
    {
        auto rounded = [&](RECT r) {
            return CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, px(18), px(18));
        };
        HRGN mask = rounded(chip);
        if (!IsRectEmpty(&note))
        {
            auto extra = rounded(note);
            CombineRgn(mask, mask, extra, RGN_OR);
            DeleteObject(extra);
        }
        if (!SetWindowRgn(hwnd, mask, TRUE))
            DeleteObject(mask);
    }

    void paint(HDC dc, HFONT font, const std::wstring &message) const
    {
        auto old = SelectObject(dc, font);
        auto oldBrush = SelectObject(dc, GetStockObject(DC_BRUSH));
        auto oldPen = SelectObject(dc, GetStockObject(NULL_PEN));
        SetBkMode(dc, TRANSPARENT);
        auto text = [&](RECT r, const wchar_t *s, COLORREF color) {
            SetTextColor(dc, color);
            DrawTextW(dc, s, -1, &r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        };
        const auto navy = RGB(20, 34, 56), white = RGB(248, 251, 255);
        SetDCBrushColor(dc, navy);
        FillRect(dc, &chip, static_cast<HBRUSH>(GetStockObject(DC_BRUSH)));
        SetDCBrushColor(dc, RGB(161, 179, 203));
        for (int i : {9, 13})
            for (int j : {12, 16, 20})
                Rectangle(dc, chip.left + px(i), chip.top + px(j), chip.left + px(i + 2), chip.top + px(j + 2));
        SetDCBrushColor(dc, RGB(71, 220, 158));
        Ellipse(dc, chip.left + px(23), chip.top + px(13), chip.left + px(31), chip.top + px(21));
        text({chip.left + px(33), chip.top, stop.left - px(2), chip.bottom}, L"Sharing", white);
        SetDCBrushColor(dc, RGB(190, 41, 64));
        RoundRect(dc, stop.left, stop.top, stop.right, stop.bottom, px(12), px(12));
        text(stop, L"Stop", white);
        if (!IsRectEmpty(&note))
        {
            SetDCBrushColor(dc, navy);
            FillRect(dc, &note, static_cast<HBRUSH>(GetStockObject(DC_BRUSH)));
            RECT line = note;
            line.left += px(8);
            line.right -= px(8);
            if (!IsRectEmpty(&cancel))
            {
                text(cancel, L"Cancel", RGB(155, 201, 255));
                line.right = cancel.left;
            }
            text(line, message.c_str() + (!IsRectEmpty(&cancel) && !message.empty()), white);
        }
        SelectObject(dc, oldPen);
        SelectObject(dc, oldBrush);
        SelectObject(dc, old);
    }
};
