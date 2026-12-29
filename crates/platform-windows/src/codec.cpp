#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mftransform.h>
#include <mferror.h>
#include <wmcodecdsp.h>
#include <codecapi.h>
#include <wrl/client.h>
#include <algorithm>
#include <vector>
#include <cstring>
using Microsoft::WRL::ComPtr;

// Resolve Media Foundation at run time so that editions without the Media
// Feature Pack can still use the independently decodable JPEG fallback.
struct Functions
{
    HMODULE module = LoadLibraryExW(L"mfplat.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    template <class T> T get(const char *name)
    {
        return reinterpret_cast<T>(module ? GetProcAddress(module, name) : nullptr);
    }
    decltype(&MFStartup) start = get<decltype(&MFStartup)>("MFStartup");
    decltype(&MFShutdown) stop = get<decltype(&MFShutdown)>("MFShutdown");
    decltype(&MFCreateMediaType) type = get<decltype(&MFCreateMediaType)>("MFCreateMediaType");
    decltype(&MFCreateMemoryBuffer) memory = get<decltype(&MFCreateMemoryBuffer)>("MFCreateMemoryBuffer");
    decltype(&MFCreateSample) sample = get<decltype(&MFCreateSample)>("MFCreateSample");
    decltype(&MFTEnumEx) enumerate = get<decltype(&MFTEnumEx)>("MFTEnumEx");
    bool present() const
    {
        return start && stop && type && memory && sample && enumerate;
    }
};
static Functions &api()
{
    static Functions functions;
    return functions;
}

#include "colour.h"
using colour::toNv12;
using colour::fromNv12;
struct Codec
{
    HRESULT apt = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    bool started = false, encode = false, hw = false;
    int w, h, stride, rows;
    LONGLONG frame = 0, duration = 0;
    ComPtr<IMFTransform> mft;
    ComPtr<IMFMediaEventGenerator> events;
    ComPtr<IMFActivate> active;
    int need = 0, have = 0;
    HANDLE pollTimer = nullptr;
    ~Codec()
    {
        if (pollTimer)
            CloseHandle(pollTimer);
        if (mft)
        {
            mft->ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            mft->ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
        events.Reset();
        mft.Reset();
        if (active)
            active->ShutdownObject();
        active.Reset();
        if (started)
            api().stop();
        if (SUCCEEDED(apt))
            CoUninitialize();
    }
    bool hardware()
    {
        MFT_REGISTER_TYPE_INFO in{MFMediaType_Video, encode ? MFVideoFormat_NV12 : MFVideoFormat_H264};
        MFT_REGISTER_TYPE_INFO out{MFMediaType_Video, encode ? MFVideoFormat_H264 : MFVideoFormat_NV12};
        IMFActivate **list = nullptr;
        UINT32 count = 0;
        if (FAILED(api().enumerate(encode ? MFT_CATEGORY_VIDEO_ENCODER : MFT_CATEGORY_VIDEO_DECODER,
                                   MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, &in, &out, &list, &count)))
            return false;
        for (UINT32 i = 0; i < count; ++i)
        {
            if (!mft && SUCCEEDED(list[i]->ActivateObject(IID_PPV_ARGS(&mft))))
                active = list[i];
            list[i]->Release();
        }
        CoTaskMemFree(list);
        if (!mft || FAILED(mft.As(&events)))
            return false;
        ComPtr<IMFAttributes> a;
        return SUCCEEDED(mft->GetAttributes(&a)) && SUCCEEDED(a->SetUINT32(MF_TRANSFORM_ASYNC_UNLOCK, 1));
    }
    void option(const GUID &key, DWORD value, bool boolean = false)
    {
        ComPtr<ICodecAPI> options;
        if (FAILED(mft.As(&options)))
            return;
        VARIANT v{};
        v.vt = boolean ? VT_BOOL : VT_UI4;
        if (boolean)
            v.boolVal = value ? VARIANT_TRUE : VARIANT_FALSE;
        else
            v.ulVal = value;
        options->SetValue(&key, &v);
    }
    bool chooseOutput()
    {
        ComPtr<IMFMediaType> type;
        for (DWORD n = 0; n < 64 && SUCCEEDED(mft->GetOutputAvailableType(0, n, &type)); n++)
        {
            GUID sub = {};
            UINT64 dims = 0;
            if (FAILED(type->GetGUID(MF_MT_SUBTYPE, &sub)) || sub != MFVideoFormat_NV12)
                continue;
            if (FAILED(type->GetUINT64(MF_MT_FRAME_SIZE, &dims)))
                continue;
            stride = int(dims >> 32);
            rows = int(dims & 0xffffffff);
            if (stride < w || stride > w + 32 || rows < h || rows > h + 32)
                continue;
            UINT32 pitch = 0;
            if (SUCCEEDED(type->GetUINT32(MF_MT_DEFAULT_STRIDE, &pitch)) && pitch >= UINT(w) && pitch < 4096)
                stride = int(pitch);
            if (SUCCEEDED(mft->SetOutputType(0, type.Get(), 0)))
                return true;
        }
        return false;
    }
    bool init(bool encoder, bool fast, int width, int height, int fps)
    {
        if (!api().present() || FAILED(api().start(MF_VERSION, MFSTARTUP_FULL)))
            return false;
        started = true;
        hw = fast;
        encode = encoder;
        w = width;
        h = height;
        stride = w;
        rows = h;
        duration = 10000000 / fps;
        if (hw)
        {
            if (!hardware())
                return false;
            // Sleep(1) can take an entire scheduler tick when the app is
            // occluded. Use a dedicated short wait only while an async MFT
            // has work in flight, with the old wait on unsupported systems.
            pollTimer = CreateWaitableTimerExW(nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                                                TIMER_MODIFY_STATE | SYNCHRONIZE);
        }
        else if (FAILED(CoCreateInstance(encode ? CLSID_CMSH264EncoderMFT : CLSID_CMSH264DecoderMFT, nullptr,
                                         CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&mft))))
            return false;
        ComPtr<IMFAttributes> attrs;
        if (SUCCEEDED(mft->GetAttributes(&attrs)))
            attrs->SetUINT32(MF_LOW_LATENCY, TRUE);
        option(CODECAPI_AVLowLatencyMode, 1, true);
        if (encode)
        {
            option(CODECAPI_AVEncCommonRealTime, 1, true);
            option(CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR);
            option(CODECAPI_AVEncMPVDefaultBPictureCount, 0);
            option(CODECAPI_AVEncMPVGOPSize, fps * 2);
        }
        ComPtr<IMFMediaType> avc, nv;
        if (FAILED(api().type(&avc)) || FAILED(api().type(&nv)))
            return false;
        for (auto type : {avc.Get(), nv.Get()})
        {
            type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
            type->SetGUID(MF_MT_SUBTYPE, type == avc.Get() ? MFVideoFormat_H264 : MFVideoFormat_NV12);
            type->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
            type->SetUINT64(MF_MT_FRAME_SIZE, (UINT64(w) << 32) | UINT(h));
            type->SetUINT64(MF_MT_FRAME_RATE, (UINT64(fps) << 32) | 1);
            type->SetUINT64(MF_MT_PIXEL_ASPECT_RATIO, (1ULL << 32) | 1);
        }
        if (encode)
        {
            avc->SetUINT32(MF_MT_AVG_BITRATE, UINT32(std::clamp(w * h * (fps == 60 ? 8 : 6), 1800000, 18000000)));
            avc->SetUINT32(MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base);
            if (FAILED(mft->SetOutputType(0, avc.Get(), 0)) || FAILED(mft->SetInputType(0, nv.Get(), 0)))
                return false;
        }
        else if (FAILED(mft->SetInputType(0, avc.Get(), 0)) || !chooseOutput())
            return false;
        option(CODECAPI_AVLowLatencyMode, 1, true);
        mft->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
        mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
        return true;
    }
    bool ready(bool wantInput)
    {
        if (!hw)
            return true;
        auto start = GetTickCount64();
        int &request = wantInput ? need : have;
        while (!request)
        {
            if (GetTickCount64() - start > 120)
                return false;
            ComPtr<IMFMediaEvent> event;
            auto hr = events->GetEvent(MF_EVENT_FLAG_NO_WAIT, &event);
            if (hr == MF_E_NO_EVENTS_AVAILABLE)
            {
                LARGE_INTEGER due{};
                due.QuadPart = -5000; // 0.5 ms in relative 100 ns units
                if (pollTimer && SetWaitableTimer(pollTimer, &due, 0, nullptr, nullptr, FALSE))
                    WaitForSingleObject(pollTimer, 8);
                else
                    Sleep(1);
                continue;
            }
            if (FAILED(hr))
                return false;
            MediaEventType type;
            if (FAILED(event->GetType(&type)) || type == MEError)
                return false;
            if (type == METransformHaveOutput)
                have++;
            if (type == METransformNeedInput)
                need++;
        }
        --request;
        return true;
    }
    bool allocate(DWORD len, ComPtr<IMFSample> &sample, ComPtr<IMFMediaBuffer> &buffer)
    {
        return SUCCEEDED(api().sample(&sample)) && SUCCEEDED(api().memory(len, &buffer)) &&
               SUCCEEDED(sample->AddBuffer(buffer.Get()));
    }
    int process(const BYTE *data, DWORD len, BYTE *dest, DWORD cap)
    {
        if (!ready(true))
            return -1;
        ComPtr<IMFSample> input;
        ComPtr<IMFMediaBuffer> in;
        DWORD bytes = encode ? DWORD(w * h * 3 / 2) : len;
        if (!allocate(bytes, input, in))
            return -2;
        BYTE *p;
        if (FAILED(in->Lock(&p, nullptr, nullptr)))
            return -3;
        if (encode)
            toNv12(data, p, w, h);
        else
            memcpy(p, data, len);
        in->Unlock();
        in->SetCurrentLength(bytes);
        input->SetSampleTime(frame * duration);
        input->SetSampleDuration(duration);
        if (!frame)
        {
            input->SetUINT32(MFSampleExtension_Discontinuity, 1);
            input->SetUINT32(MFSampleExtension_CleanPoint, 1);
        }
        frame++;
        if (FAILED(mft->ProcessInput(0, input.Get(), 0)))
            return -4;
        if (!ready(false))
            return -5;
        for (int retry = 0; retry < 3; ++retry)
        {
            MFT_OUTPUT_STREAM_INFO si{};
            if (FAILED(mft->GetOutputStreamInfo(0, &si)) || si.cbSize > 16 * 1024 * 1024)
                return -6;
            MFT_OUTPUT_DATA_BUFFER out{};
            DWORD status = 0;
            ComPtr<IMFSample> sample;
            ComPtr<IMFMediaBuffer> scratch;
            if (!(si.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES))
            {
                if (!allocate(std::max(si.cbSize, DWORD(w * h * 2)), sample, scratch))
                    return -7;
                out.pSample = sample.Get();
            }
            auto hr = mft->ProcessOutput(0, 1, &out, &status);
            if (out.pEvents)
                out.pEvents->Release();
            if (out.pSample && out.pSample != sample.Get())
                sample.Attach(out.pSample);
            if (hr == MF_E_TRANSFORM_STREAM_CHANGE && !encode && chooseOutput())
                continue;
            if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT)
                return -8;
            if (FAILED(hr) || !sample)
                return -9;
            ComPtr<IMFMediaBuffer> buffer;
            DWORD n = 0;
            if (FAILED(sample->ConvertToContiguousBuffer(&buffer)) || FAILED(buffer->Lock(&p, nullptr, &n)))
                return -10;
            int result = -11;
            if (encode && n > 0 && n <= cap)
            {
                memcpy(dest, p, n);
                result = int(n);
            }
            if (!encode && n >= DWORD(stride * rows * 3 / 2) && cap >= DWORD(w * h * 4))
            {
                fromNv12(p, dest, w, h, stride, rows);
                result = w * h * 4;
            }
            buffer->Unlock();
            return result;
        }
        return -12;
    }
};
extern "C" Codec *lc_codec(bool encoder, bool hardware, int width, int height, int fps)
{
    auto codec = new Codec;
    if (!codec->init(encoder, hardware, width, height, fps))
    {
        delete codec;
        return nullptr;
    }
    return codec;
}
extern "C" int lc_process(Codec *c, const BYTE *data, DWORD len, BYTE *out, DWORD cap)
{
    return c->process(data, len, out, cap);
}
extern "C" void lc_destroy_codec(Codec *c)
{
    delete c;
}
