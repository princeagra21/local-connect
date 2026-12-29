#pragma once
#include <windows.h>
#include <iterator>

// Only well-known system shapes cross the wire. Zero keeps the cursor in the
// captured image (or hidden when Windows hides it). Never send an HCURSOR.
inline HCURSOR systemPointer(unsigned shape)
{
    static const HCURSOR cursors[] = {
        nullptr, LoadCursorW(nullptr, IDC_ARROW), LoadCursorW(nullptr, IDC_IBEAM),
        LoadCursorW(nullptr, IDC_HAND), LoadCursorW(nullptr, IDC_WAIT), LoadCursorW(nullptr, IDC_APPSTARTING),
        LoadCursorW(nullptr, IDC_CROSS), LoadCursorW(nullptr, IDC_SIZEWE), LoadCursorW(nullptr, IDC_SIZENS),
        LoadCursorW(nullptr, IDC_SIZENWSE), LoadCursorW(nullptr, IDC_SIZENESW), LoadCursorW(nullptr, IDC_SIZEALL),
        LoadCursorW(nullptr, IDC_NO), LoadCursorW(nullptr, IDC_HELP), LoadCursorW(nullptr, IDC_UPARROW)};
    return shape < std::size(cursors) ? cursors[shape] : nullptr;
}
inline BYTE pointerShape(const CURSORINFO &cursor)
{
    if (!(cursor.flags & CURSOR_SHOWING) || !cursor.hCursor)
        return 0;
    for (BYTE shape = 1; shape <= 14; ++shape)
        if (cursor.hCursor == systemPointer(shape))
            return shape;
    return 0;
}
