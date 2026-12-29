#include <windows.h>
#include <dxgi1_2.h>
#include <d3d11.h>
#include <wrl/client.h>
#include <algorithm>
#include <cmath>
#include <vector>
#include "pointer.h"
using Microsoft::WRL::ComPtr;
extern "C" bool lc_unlocked();

struct Source
{
    int sw = 0, sh = 0, w = 0, h = 0;
    HDC dc = nullptr;
    HBITMAP dib = nullptr;
    HGDIOBJ old = nullptr;
    void *bits = nullptr;
    ComPtr<ID3D11Device> gpu;
    ComPtr<ID3D11DeviceContext> context;
    ComPtr<IDXGIOutputDuplication> duplicate;
    ComPtr<ID3D11Texture2D> staging;
    std::vector<BYTE> previousGdi;
    bool initialized = false, hardwareCursor = false, separate = false;
    BYTE shape = 0;
    void setupDuplication()
    {
        ComPtr<IDXGIFactory1> factory;
        if (FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory))))
            return;
        ComPtr<IDXGIAdapter1> a;
        for (UINT i = 0; SUCCEEDED(factory->EnumAdapters1(i, &a)); i++)
        {
            ComPtr<IDXGIOutput> out;
            for (UINT j = 0; SUCCEEDED(a->EnumOutputs(j, &out)); j++)
            {
                DXGI_OUTPUT_DESC desc{};
                if (FAILED(out->GetDesc(&desc)) || !desc.AttachedToDesktop || desc.DesktopCoordinates.left ||
                    desc.DesktopCoordinates.top || desc.Rotation != DXGI_MODE_ROTATION_IDENTITY)
                    continue;
                ComPtr<IDXGIOutput1> output;
                if (FAILED(out.As(&output)))
                    return;
                if (FAILED(D3D11CreateDevice(a.Get(), D3D_DRIVER_TYPE_UNKNOWN, nullptr,
                                             D3D11_CREATE_DEVICE_BGRA_SUPPORT, nullptr, 0, D3D11_SDK_VERSION, &gpu,
                                             nullptr, &context)))
                    return;
                output->DuplicateOutput(gpu.Get(), &duplicate);
                return;
            }
        }
    }
    Source(int maxw, int maxh)
    {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        sw = GetSystemMetrics(SM_CXSCREEN);
        sh = GetSystemMetrics(SM_CYSCREEN);
        if (sw < 2 || sh < 2)
            return;
        double scale = std::min({1.0, double(maxw) / sw, double(maxh) / sh});
        w = int(sw * scale) & ~1;
        h = int(sh * scale) & ~1;
        BITMAPINFO bi{};
        bi.bmiHeader = {sizeof(BITMAPINFOHEADER), w, -h, 1, 32, BI_RGB};
        dc = CreateCompatibleDC(nullptr);
        if (!dc)
            return;
        dib = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, nullptr, 0);
        if (!dib)
            return;
        old = SelectObject(dc, dib);
        SetStretchBltMode(dc, HALFTONE);
        SetBrushOrgEx(dc, 0, 0, nullptr);
        setupDuplication();
    }
    ~Source()
    {
        if (old)
            SelectObject(dc, old);
        if (dib)
            DeleteObject(dib);
        if (dc)
            DeleteDC(dc);
    }
    bool copyGpu(IDXGIResource *resource)
    {
        ComPtr<ID3D11Texture2D> raw;
        if (FAILED(resource->QueryInterface(IID_PPV_ARGS(&raw))))
            return false;
        D3D11_TEXTURE2D_DESC desc;
        raw->GetDesc(&desc);
        if (int(desc.Width) != sw || int(desc.Height) != sh || desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM)
            return false;
        if (!staging)
        {
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            if (FAILED(gpu->CreateTexture2D(&desc, nullptr, &staging)))
                return false;
        }
        context->CopyResource(staging.Get(), raw.Get());
        D3D11_MAPPED_SUBRESOURCE mapped{};
        if (FAILED(context->Map(staging.Get(), 0, D3D11_MAP_READ, 0, &mapped)))
            return false;
        if (sw == w && sh == h)
        {
            const UINT row = w * 4;
            if (mapped.RowPitch == row)
                memcpy(bits, mapped.pData, size_t(row) * h);
            else
                for (int y = 0; y < h; ++y)
                    memcpy(static_cast<BYTE *>(bits) + row * y,
                           static_cast<BYTE *>(mapped.pData) + mapped.RowPitch * y, row);
            context->Unmap(staging.Get(), 0);
            return true;
        }
        BITMAPINFO bi{};
        bi.bmiHeader = {sizeof(BITMAPINFOHEADER), LONG(mapped.RowPitch / 4), -sh, 1, 32, BI_RGB};
        int result = StretchDIBits(dc, 0, 0, w, h, 0, 0, sw, sh, mapped.pData, &bi, DIB_RGB_COLORS, SRCCOPY);
        context->Unmap(staging.Get(), 0);
        return result > 0;
    }
    int capture(BYTE *pointer)
    {
        if (!bits || !lc_unlocked())
            return -1;
        if (sw != GetSystemMetrics(SM_CXSCREEN) || sh != GetSystemMetrics(SM_CYSCREEN))
            return -2;
        bool copied = false, needsCursor = true;
        if (pointer)
            *pointer = shape;
        CURSORINFO cursor = {sizeof(CURSORINFO)};
        bool queried = false;
        if (duplicate)
        {
            ComPtr<IDXGIResource> resource;
            DXGI_OUTDUPL_FRAME_INFO info{};
            HRESULT hr = duplicate->AcquireNextFrame(12, &info, &resource);
            if (hr == DXGI_ERROR_WAIT_TIMEOUT && initialized)
                return 0;
            if (SUCCEEDED(hr))
            {
                if (info.LastMouseUpdateTime.QuadPart != 0)
                    hardwareCursor = info.PointerPosition.Visible != 0;
                needsCursor = hardwareCursor;
                if (pointer && needsCursor)
                {
                    queried = GetCursorInfo(&cursor) != FALSE;
                    // A hardware pointer moving over an unchanged desktop changes
                    // no video pixels. Reuse the clean DIB for the codec's idle tail.
                    if (separate && queried && !info.LastPresentTime.QuadPart && pointerShape(cursor))
                    {
                        *pointer = shape = pointerShape(cursor);
                        duplicate->ReleaseFrame();
                        return 0;
                    }
                }
                copied = copyGpu(resource.Get());
                duplicate->ReleaseFrame();
            }
            if (FAILED(hr) && hr != DXGI_ERROR_WAIT_TIMEOUT)
                duplicate.Reset();
        }
        const bool usingGdi = !copied;
        if (!copied)
        {
            HDC screen = GetDC(nullptr);
            if (!screen)
                return -1;
            copied = StretchBlt(dc, 0, 0, w, h, screen, 0, 0, sw, sh, SRCCOPY | CAPTUREBLT) != 0;
            ReleaseDC(nullptr, screen);
            needsCursor = true;
        }
        if (!copied)
            return -1;
        shape = 0;
        if (needsCursor && (queried || GetCursorInfo(&cursor)) && (cursor.flags & CURSOR_SHOWING))
        {
            if (pointer)
                shape = pointerShape(cursor);
            ICONINFO ii{};
            if (!shape && GetIconInfo(cursor.hCursor, &ii))
            {
                DrawIconEx(dc, MulDiv(cursor.ptScreenPos.x - int(ii.xHotspot), w, sw),
                           MulDiv(cursor.ptScreenPos.y - int(ii.yHotspot), h, sh), cursor.hCursor,
                           MulDiv(GetSystemMetrics(SM_CXCURSOR), w, sw), MulDiv(GetSystemMetrics(SM_CYCURSOR), h, sh),
                           0, nullptr, DI_NORMAL);
                if (ii.hbmColor)
                    DeleteObject(ii.hbmColor);
                if (ii.hbmMask)
                    DeleteObject(ii.hbmMask);
            }
        }
        separate = shape != 0;
        if (pointer)
            *pointer = shape;
        GdiFlush();
        initialized = true;
        // DXGI already notifies us of screen/pointer changes. Only the
        // polling GDI path needs to compare images, including its cursor.
        if (usingGdi)
        {
            const size_t n = size_t(w) * h * 4;
            if (previousGdi.size() == n && !memcmp(previousGdi.data(), bits, n))
                return 0;
            previousGdi.resize(n);
            memcpy(previousGdi.data(), bits, n);
        }
        else
            previousGdi.clear();
        return 1;
    }
};
extern "C" Source *lc_source(int w, int h, int *width, int *height)
{
    auto s = new Source(w, h);
    if (!s->bits)
    {
        delete s;
        return nullptr;
    }
    *width = s->w;
    *height = s->h;
    return s;
}
extern "C" int lc_frame(Source *s, void **bits, BYTE *pointer)
{
    *bits = s->bits;
    return s->capture(pointer);
}
extern "C" void lc_source_drop(Source *s)
{
    delete s;
}
