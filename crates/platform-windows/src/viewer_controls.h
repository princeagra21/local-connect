#pragma once
#include <windows.h>
#include <d2d1.h>
#include <dwrite.h>
#include <wrl/client.h>
#include <algorithm>
#include <cmath>
#include <string>

// All coordinates are client pixels. Video and controls share one Direct2D presentation.
struct ViewerControls
{
    enum Hit { None, Arrow, Panel, Minimize, Window, Disconnect, Notice, Cancel };
    RECT arrow{}, panel{}, rows[3]{}, notice{}, cancel{};
    bool open = false, transfer = false;
    Hit hover = None;
    ULONGLONG expandAt = 0, closeAt = 0;
    float scale = 1;
    Microsoft::WRL::ComPtr<IDWriteFactory> writer;
    Microsoft::WRL::ComPtr<IDWriteTextFormat> label;
    Microsoft::WRL::ComPtr<ID2D1SolidColorBrush> brush;

    int px(int n) const { return int(std::round(n * scale)); }

    void layout(int width, int height, float dpi, const std::wstring &info)
    {
        if (dpi != scale)
            label.Reset();
        scale = dpi;
        int mid = height / 2;
        arrow = {0, mid - px(23), px(24), mid + px(23)};
        int left = arrow.right;
        // At the smallest window size, reserve a separate band for transfer
        // progress so neither Disconnect nor Cancel can cover the other.
        int available = std::max(0, height - (info.empty() ? 0 : px(56)));
        int panelHeight = std::min(available, px(156));
        int top = std::clamp(mid - panelHeight / 2, 0, available - panelHeight);
        panel = {left, top, std::min(width, left + px(212)), top + panelHeight};
        int rowHeight = std::min(px(38), panelHeight / 4);
        for (int i = 0; i < 3; ++i)
        {
            int y = top + rowHeight * (i + 1);
            rows[i] = {left + px(6), y, panel.right - px(6), y + rowHeight - px(2)};
        }
        notice = cancel = {};
        transfer = !info.empty() && info[0] == L'%';
        if (!info.empty())
        {
            int w = std::min(width - px(16), px(460));
            notice = {(width - w) / 2, height - px(49), (width + w) / 2, height - px(9)};
            if (transfer)
                cancel = {notice.right - px(76), notice.top, notice.right, notice.bottom};
        }
    }

    Hit hit(POINT p) const
    {
        if (PtInRect(&arrow, p))
            return Arrow;
        if (open && PtInRect(&panel, p))
        {
            for (int i = 0; i < 3; ++i)
                if (PtInRect(&rows[i], p))
                    return Hit(Minimize + i);
            return Panel;
        }
        if (transfer && PtInRect(&cancel, p))
            return Cancel;
        return PtInRect(&notice, p) ? Notice : None;
    }

    // Entering the tab briefly while moving over the desktop must not open it.
    // A grace interval lets the user cross the tab into the menu.
    bool move(Hit next, ULONGLONG now)
    {
        if (next == hover)
            return false;
        hover = next;
        expandAt = !open && next == Arrow ? now + 220 : 0;
        closeAt = open && (next == None || next == Notice || next == Cancel) ? now + 280 : 0;
        return true;
    }
    bool dismiss()
    {
        bool changed = open || hover != None;
        expandAt = closeAt = 0;
        open = false;
        hover = None;
        return changed;
    }
    bool tick(ULONGLONG now)
    {
        if (closeAt && now >= closeAt)
            return dismiss();
        if (!expandAt || now < expandAt)
            return false;
        expandAt = 0;
        open = true;
        return true;
    }
    void toggle()
    {
        expandAt = closeAt = 0;
        open = !open;
    }

    bool prepare(ID2D1RenderTarget *target)
    {
        if (!brush && FAILED(target->CreateSolidColorBrush(D2D1::ColorF(0xffffff), &brush)))
            return false;
        if (!writer && FAILED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                                 reinterpret_cast<IUnknown **>(writer.GetAddressOf()))))
            return false;
        if (!label)
        {
            if (FAILED(writer->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                                                 DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL,
                                                 13.0f * scale, L"en-us", &label)))
                return false;
            label->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            label->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            Microsoft::WRL::ComPtr<IDWriteInlineObject> dots;
            DWRITE_TRIMMING trim{DWRITE_TRIMMING_GRANULARITY_CHARACTER, 0, 0};
            if (SUCCEEDED(writer->CreateEllipsisTrimmingSign(label.Get(), &dots)))
                label->SetTrimming(&trim, dots.Get());
        }
        return true;
    }

    void paint(ID2D1RenderTarget *target, const std::wstring &title, const std::wstring &info, bool full)
    {
        auto box = [](RECT r) { return D2D1::RectF(float(r.left), float(r.top), float(r.right), float(r.bottom)); };
        auto tint = [&](UINT color, float alpha = 1.f) { brush->SetColor(D2D1::ColorF(color, alpha)); };
        auto fill = [&](RECT r, UINT color, int radius, float alpha = 1.f) {
            tint(color, alpha);
            float d = radius * scale;
            target->FillRoundedRectangle(D2D1::RoundedRect(box(r), d, d), brush.Get());
        };
        auto text = [&](RECT r, const std::wstring &value, UINT color) {
            tint(color);
            target->DrawTextW(value.c_str(), UINT32(value.size()), label.Get(), box(r), brush.Get(),
                              D2D1_DRAW_TEXT_OPTIONS_CLIP);
        };
        auto line = [&](float x, float y, float x2, float y2, float weight = 1.5f) {
            target->DrawLine({x, y}, {x2, y2}, brush.Get(), scale * weight);
        };
        const UINT white = 0xf5f8ff, red = 0xff9ea6;
        RECT tab = arrow;
        tab.left -= px(8);
        fill(tab, open || hover == Arrow ? 0x245ee5 : 0x162642, 9, .94f);
        float x = px(12), y = float(arrow.top + arrow.bottom) / 2;
        float d = (open ? -2.5f : 2.5f) * scale;
        tint(white);
        line(x - d, y - px(5), x + d, y, 2);
        line(x + d, y, x - d, y + px(5), 2);
        if (!info.empty())
        {
            fill(notice, 0x15233b, 10, .97f);
            RECT body = notice;
            body.left += px(12);
            body.right = (transfer ? cancel.left : notice.right) - px(8);
            text(body, info.substr(transfer ? 1 : 0), white);
            if (transfer)
            {
                RECT button = cancel;
                button.left += px(9);
                text(button, L"Cancel", hover == Cancel ? white : 0x9ac5ff);
            }
        }
        if (!open)
            return;
        fill(panel, 0x131f35, 12, .98f);
        RECT caption = {panel.left + px(32), panel.top, panel.right - px(10), rows[0].top};
        tint(0x48db9e);
        target->FillEllipse(D2D1::Ellipse({float(panel.left + px(18)), float(panel.top + rows[0].top) / 2},
                                           4 * scale, 4 * scale), brush.Get());
        text(caption, title, 0xc6d5ef);
        const wchar_t *names[] = {L"Minimize", full ? L"Window mode" : L"Full screen", L"Disconnect"};
        for (int i = 0; i < 3; ++i)
        {
            RECT item = rows[i];
            if (hover == Hit(Minimize + i))
                fill(item, i == 2 ? 0x582539 : 0x2a405f, 7);
            x = float(item.left + px(17));
            y = float(item.top + item.bottom) / 2;
            float r = 6 * scale;
            item.left += px(36);
            text(item, names[i], i == 2 ? red : white);
            if (i == 0)
                line(x - r, y + r / 2, x + r, y + r / 2);
            else if (i == 1)
                target->DrawRectangle({x - r, y - r * .8f, x + r, y + r * .8f}, brush.Get(), 1.5f * scale);
            else
            {
                line(x - r, y - r, x + r, y + r);
                line(x + r, y - r, x - r, y + r);
            }
        }
    }
};
