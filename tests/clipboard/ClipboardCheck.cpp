// Standalone. Exercise real Windows Shell data objects and HDROP handles,
// replacing the shared clipboard storage so no user clipboard is read or written.
#include <winsock2.h>
#include <windows.h>
#include <shlobj.h>
#include <wrl/client.h>
#include <cassert>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <map>
using Microsoft::WRL::ComPtr;
namespace fs = std::filesystem;
namespace fixture
{
    static ComPtr<IDataObject> source;
    static std::map<UINT, HANDLE> formats;
    static DWORD seq = 1;
    static int busy = 0;
    static bool open(HWND)
    {
        if (!busy)
            return true;
        --busy;
        return false;
    }
    static void close() {}
    static bool empty()
    {
        source.Reset();
        for (auto item : formats)
            GlobalFree(item.second);
        formats.clear();
        ++seq;
        return true;
    }
    static FORMATETC spec(UINT f) { return {CLIPFORMAT(f), nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}; }
    static BOOL has(UINT f)
    {
        auto request = spec(f);
        return formats.count(f) || (source && source->QueryGetData(&request) == S_OK);
    }
    static HANDLE put(UINT f, HANDLE h)
    {
        ++seq;
        return formats[f] = h;
    }
    static HANDLE get(UINT f)
    {
        if (formats.count(f))
            return formats[f];
        auto request = spec(f);
        STGMEDIUM data{};
        if (!source || FAILED(source->GetData(&request, &data)))
            return nullptr;
        auto copy = OleDuplicateData(data.hGlobal, CLIPFORMAT(f), 0);
        ReleaseStgMedium(&data);
        return put(f, copy); // First read renders the delayed format.
    }
}
#define OpenClipboard fixture::open
#define CloseClipboard fixture::close
#define EmptyClipboard fixture::empty
#define SetClipboardData fixture::put
#define GetClipboardData fixture::get
#define IsClipboardFormatAvailable fixture::has
#define GetClipboardSequenceNumber() fixture::seq
#include "../../crates/platform-windows/src/system.cpp"

// Let the Shell consume our data object as a file selection, then copy it
// into an empty test directory without invoking Explorer UI.
static void paste(const fs::path &dest)
{
    ComPtr<IDataObject> data;
    assert(SUCCEEDED(SHCreateDataObject(nullptr, 0, nullptr, nullptr, IID_PPV_ARGS(&data))));
    for (auto f : {UINT(CF_HDROP), RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT),
                   RegisterClipboardFormatW(CFSTR_SHELLIDLIST)})
    {
        auto spec = fixture::spec(f);
        STGMEDIUM value{};
        value.tymed = TYMED_HGLOBAL;
        value.hGlobal = OleDuplicateData(fixture::get(f), CLIPFORMAT(f), 0);
        assert(value.hGlobal && SUCCEEDED(data->SetData(&spec, &value, TRUE)));
    }
    ComPtr<IShellItemArray> files;
    assert(SUCCEEDED(SHCreateShellItemArrayFromDataObject(data.Get(), IID_PPV_ARGS(&files))));
    DWORD count = 0;
    assert(SUCCEEDED(files->GetCount(&count)) && count == 2);
    ComPtr<IShellItem> folder;
    assert(SUCCEEDED(SHCreateItemFromParsingName(dest.c_str(), nullptr, IID_PPV_ARGS(&folder))));
    ComPtr<IFileOperation> op;
    assert(SUCCEEDED(CoCreateInstance(CLSID_FileOperation, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&op))));
    assert(SUCCEEDED(op->SetOperationFlags(FOF_NO_UI)));
    assert(SUCCEEDED(op->CopyItems(files.Get(), folder.Get())));
    assert(SUCCEEDED(op->PerformOperations()));
}
int main()
{
    assert(SUCCEEDED(OleInitialize(nullptr)));
    auto root = fs::temp_directory_path() / ("lc-clipboard-" + std::to_string(GetCurrentProcessId()) +
                                             "-" + std::to_string(GetTickCount64()));
    assert(fs::create_directory(root));
    auto file = root / L"नमस्ते test 1.txt";
    std::ofstream(file) << "test data";
    ComPtr<IShellItem> item;
    assert(SUCCEEDED(SHCreateItemFromParsingName(file.c_str(), nullptr, IID_PPV_ARGS(&item))));
    assert(SUCCEEDED(item->BindToHandler(nullptr, BHID_DataObject, IID_PPV_ARGS(&fixture::source))));
    auto seq = lc_sequence(), before = seq;
    wchar_t paths[4096]{};
    fixture::busy = 1;
    assert(lc_read(&seq, paths, 4096) == -1);
    assert(lc_read(&seq, paths, 4096) == 2 && fs::equivalent(paths, file));
    assert(seq != before && seq == lc_sequence());
    DWORD off = 0;
    assert(put(RegisterClipboardFormatW(L"CanUploadToCloudClipboard"), &off, sizeof off));
    seq = lc_sequence();
    assert(lc_read(&seq, paths, 4096) == -4);
    auto second = root / "empty.bin";
    std::ofstream(second).close();
    auto len = unsigned(wcslen(paths) + 1);
    wcscpy_s(paths + len, 4096 - len, second.c_str());
    len += unsigned(second.native().size() + 2);
    assert(lc_write(&before, 2, paths, len) == 0 && lc_sequence() == seq);
    fixture::busy = 1;
    assert(lc_write(&seq, 2, paths, len) == -1 && seq == lc_sequence());
    assert(lc_write(&seq, 2, paths, len) == 1 && seq == lc_sequence());
    auto drop = (HDROP)fixture::get(CF_HDROP);
    assert(DragQueryFileW(drop, 0xffffffff, nullptr, 0) == 2);
    assert(DragQueryFileW(drop, 0, paths, 4096) && fs::equivalent(paths, file));
    assert(lc_read(&seq, paths, 4096) == 0); // do not resend our own file list
    auto effect = fixture::get(RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT));
    assert(effect && *static_cast<DWORD *>(GlobalLock(effect)) == DROPEFFECT_COPY);
    GlobalUnlock(effect);
    auto dest = root / L"paste";
    assert(fs::create_directory(dest));
    paste(dest);
    DWORD copied = DROPEFFECT_COPY;
    assert(put(RegisterClipboardFormatW(CFSTR_PERFORMEDDROPEFFECT), &copied, sizeof copied));
    assert(seq != lc_sequence());
    assert(!lc_drop_live(&seq, second.c_str()));
    fixture::busy = 1;
    assert(lc_drop_live(&seq, paths) && seq != lc_sequence());
    assert(lc_drop_live(&seq, paths) && seq == lc_sequence());
    auto copy = dest / file.filename(), empty = dest / second.filename();
    std::string content;
    std::getline(std::ifstream(copy), content);
    assert(content == "test data" && fs::file_size(empty) == 0);
    assert(lc_write(&seq, 0, nullptr, 0) == 1);
    assert(!lc_drop_live(&seq, paths));
    item.Reset();
    OleUninitialize();
    fs::remove(file);
    fs::remove(second);
    fs::remove(copy);
    fs::remove(empty);
    fs::remove(dest);
    fs::remove(root);
    puts("PASS Shell selection, delayed rendering, busy clipboard, stale write, Unicode and empty file paste");
}
