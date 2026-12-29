#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <wincrypt.h>
#include <shellapi.h>
#include <shlobj.h>
#include <wtsapi32.h>
#include <netlistmgr.h>
#include <netfw.h>
#include <iphlpapi.h>
#include <wrl/client.h>
#include <vector>
#include <string>
#include <cstring>
using Microsoft::WRL::ComPtr;

extern "C" int lc_secret(bool seal, BYTE *in, DWORD len, BYTE *out, DWORD cap)
{
    DATA_BLOB src{len, in}, dst{};
    if (!(seal ? CryptProtectData(&src, L"Local Connect identity", nullptr, nullptr, nullptr, CRYPTPROTECT_UI_FORBIDDEN,
                                  &dst)
               : CryptUnprotectData(&src, nullptr, nullptr, nullptr, nullptr, CRYPTPROTECT_UI_FORBIDDEN, &dst)))
        return 0;
    int n = 0;
    if (dst.cbData <= cap)
    {
        memcpy(out, dst.pbData, dst.cbData);
        n = dst.cbData;
    }
    SecureZeroMemory(dst.pbData, dst.cbData);
    LocalFree(dst.pbData);
    return n;
}

struct Apartment
{
    HRESULT hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    ~Apartment()
    {
        if (SUCCEEDED(hr))
            CoUninitialize();
    }
};

// Inspect only enabled inbound UDP rules for this executable and profile.
// This is a configuration hint. Group policy, ranges and peer reachability
// still require checking from the other end. No firewall settings are written.
static bool includesPort(const wchar_t *s, unsigned port)
{
    if (!s || !*s || !wcscmp(s, L"*"))
        return true;
    while (*s)
    {
        wchar_t *end = nullptr;
        unsigned low = wcstoul(s, &end, 10), high = low;
        if (end == s)
            return false;
        if (*end == L'-')
        {
            auto p = end + 1;
            high = wcstoul(p, &end, 10);
            if (p == end)
                return false;
        }
        if (port >= low && port <= high)
            return true;
        if (*end != L',')
            return false;
        s = end + 1;
    }
    return false;
}

extern "C" int lc_rule_hint(long profile, unsigned port)
{
    Apartment init;
    wchar_t path[32768]{};
    DWORD n = GetModuleFileNameW(nullptr, path, ARRAYSIZE(path));
    if (!n || n >= ARRAYSIZE(path))
        return -1;
    ComPtr<INetFwPolicy2> policy;
    ComPtr<INetFwRules> rules;
    ComPtr<IUnknown> all;
    ComPtr<IEnumVARIANT> list;
    if (FAILED(CoCreateInstance(__uuidof(NetFwPolicy2), nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&policy))) ||
        FAILED(policy->get_Rules(&rules)) || FAILED(rules->get__NewEnum(&all)) || FAILED(all.As(&list)))
        return -1;
    int flags = 0;
    for (;;)
    {
        VARIANT item{};
        ULONG count = 0;
        auto hr = list->Next(1, &item, &count);
        if (hr != S_OK)
            return hr == S_FALSE ? flags : -1;
        ComPtr<INetFwRule> rule;
        if (item.vt == VT_DISPATCH && item.pdispVal)
            item.pdispVal->QueryInterface(IID_PPV_ARGS(&rule));
        VariantClear(&item);
        VARIANT_BOOL enabled = VARIANT_FALSE;
        NET_FW_RULE_DIRECTION dir{};
        NET_FW_ACTION action{};
        long profiles = 0, protocol = 0;
        if (!rule || FAILED(rule->get_Enabled(&enabled)) || !enabled ||
            FAILED(rule->get_Direction(&dir)) || dir != NET_FW_RULE_DIR_IN ||
            FAILED(rule->get_Profiles(&profiles)) || !(profiles & profile) ||
            FAILED(rule->get_Protocol(&protocol)) || (protocol != NET_FW_IP_PROTOCOL_UDP && protocol != NET_FW_IP_PROTOCOL_ANY) ||
            FAILED(rule->get_Action(&action)))
            continue;
        BSTR app = nullptr;
        bool match = SUCCEEDED(rule->get_ApplicationName(&app)) && app && !_wcsicmp(app, path);
        SysFreeString(app);
        if (!match)
            continue;
        BSTR ports = nullptr;
        if (protocol == NET_FW_IP_PROTOCOL_UDP && FAILED(rule->get_LocalPorts(&ports)))
            continue;
        int matched = (includesPort(ports, port) ? 1 : 0) | (includesPort(ports, 47182) ? 2 : 0);
        SysFreeString(ports);
        flags |= action == NET_FW_ACTION_BLOCK ? matched << 2 : matched;
    }
}

struct LanInterface
{
    unsigned ip, prefix, index, kind, policy;
    GUID network;
    wchar_t alias[257];
};
static bool virtualMachine()
{
    wchar_t model[128]{};
    DWORD size = sizeof(model);
    if (RegGetValueW(HKEY_LOCAL_MACHINE, L"HARDWARE\\DESCRIPTION\\System\\BIOS", L"SystemProductName", RRF_RT_REG_SZ,
                     nullptr, model, &size) == ERROR_SUCCESS &&
        !_wcsicmp(model, L"Virtual Machine"))
        return true;
    HKEY key;
    if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, L"SOFTWARE\\Microsoft\\Virtual Machine\\Guest\\Parameters", 0,
                      KEY_QUERY_VALUE | KEY_WOW64_64KEY, &key) != ERROR_SUCCESS)
        return false;
    RegCloseKey(key);
    return true;
}
extern "C" unsigned lc_networks(LanInterface *out, unsigned capacity)
{
    Apartment init;
    struct Profile
    {
        NET_LUID id;
        GUID network;
        NLM_NETWORK_CATEGORY category;
    };
    std::vector<Profile> profiles;
    ComPtr<INetworkListManager> list;
    ComPtr<IEnumNetworkConnections> items;
    if (SUCCEEDED(CoCreateInstance(CLSID_NetworkListManager, nullptr, CLSCTX_ALL, IID_PPV_ARGS(&list))) &&
        SUCCEEDED(list->GetNetworkConnections(&items)))
    {
        ComPtr<INetworkConnection> connection;
        ULONG count;
        while (items->Next(1, &connection, &count) == S_OK)
        {
            ComPtr<INetwork> net;
            GUID guid;
            Profile p{};
            if (FAILED(connection->GetNetwork(&net)) || FAILED(net->GetCategory(&p.category)) ||
                FAILED(net->GetNetworkId(&p.network)) || FAILED(connection->GetAdapterId(&guid)) ||
                ConvertInterfaceGuidToLuid(&guid, &p.id) != NO_ERROR)
                continue;
            profiles.push_back(p);
        }
    }
    // The Windows-managed Hyper-V Default Switch may have no NLM profile.
    // Enumerate unicast addresses independently from the profile lookup.
    PMIB_UNICASTIPADDRESS_TABLE addresses = nullptr;
    if (GetUnicastIpAddressTable(AF_INET, &addresses) != NO_ERROR)
        return 0;
    unsigned n = 0;
    for (ULONG i = 0; i < addresses->NumEntries && n < capacity; i++)
    {
        auto &row = addresses->Table[i];
        auto ip = ntohl(row.Address.Ipv4.sin_addr.s_addr);
        if (row.SkipAsSource || row.DadState != IpDadStatePreferred || row.OnLinkPrefixLength < 8 ||
            row.OnLinkPrefixLength > 30 || !((ip >> 24) == 10 || (ip >> 16) == 0xc0a8 || (ip >> 20) == 0xac1))
            continue;
        MIB_IF_ROW2 iface{};
        iface.InterfaceLuid = row.InterfaceLuid;
        if (GetIfEntry2(&iface) != NO_ERROR || iface.OperStatus != IfOperStatusUp ||
            (iface.Type != IF_TYPE_ETHERNET_CSMACD && iface.Type != IF_TYPE_IEEE80211))
            continue;
        bool isHyper = wcsstr(iface.Description, L"Hyper-V") != nullptr;
        if (!isHyper && !iface.InterfaceAndOperStatusFlags.HardwareInterface)
            continue;
        if (isHyper && (wcsstr(iface.Alias, L"WSL") || wcsstr(iface.Alias, L"Docker")))
            continue;
        LanInterface info{};
        info.ip = ip;
        info.prefix = row.OnLinkPrefixLength;
        info.index = row.InterfaceIndex;
        info.kind = isHyper ? 2 : (iface.Type == IF_TYPE_IEEE80211 ? 1 : 0);
        wcscpy_s(info.alias, iface.Alias);
        bool builtin = isHyper && !_wcsicmp(iface.Alias, L"vEthernet (Default Switch)");
        info.policy = builtin ? 1 : 0;
        for (auto &p : profiles)
        {
            if (p.id.Value != row.InterfaceLuid.Value)
                continue;
            info.network = p.network;
            info.policy =
                p.category == NLM_NETWORK_CATEGORY_PRIVATE ? 1 : (p.category == NLM_NETWORK_CATEGORY_PUBLIC ? 2 : 3);
            if (info.policy != 1)
                break;
        }
        if (info.policy == 0 && !isHyper)
            continue;
        out[n++] = info;
    }
    FreeMibTable(addresses);
    return n;
}

extern "C" int lc_session()
{
    DWORD id = 0;
    static const bool vm = virtualMachine();
    if (!ProcessIdToSessionId(GetCurrentProcessId(), &id) || !id)
        return 1;
    if (id != WTSGetActiveConsoleSessionId() && !vm)
        return 2;
    HDESK desktop = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    if (!desktop)
        return 3;
    wchar_t name[64]{};
    DWORD size = 0;
    bool normal =
        GetUserObjectInformationW(desktop, UOI_NAME, name, sizeof(name), &size) && !_wcsicmp(name, L"Default");
    CloseDesktop(desktop);
    if (!normal)
        return 4;
    LPWSTR info = nullptr;
    if (!WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, id, WTSSessionInfoEx, &info, &size))
        return 5;
    auto w = reinterpret_cast<WTSINFOEXW *>(info);
    int reason = 0;
    if (size < sizeof(*w) || w->Level != 1)
        reason = 6;
    else if (w->Data.WTSInfoExLevel1.SessionState != WTSActive)
        reason = 7;
    else if (w->Data.WTSInfoExLevel1.SessionFlags != WTS_SESSIONSTATE_UNLOCK)
        reason = 8;
    WTSFreeMemory(info);
    return reason;
}
extern "C" bool lc_unlocked()
{
    return lc_session() == 0;
}
static const wchar_t runKey[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
extern "C" bool lc_startup(int op)
{
    wchar_t path[32768] = {}, value[32768] = {};
    if (!GetModuleFileNameW(nullptr, path, 32767))
        return false;
    std::wstring target = L"\"" + std::wstring(path) + L"\" --tray";
    if (op == 1)
        RegSetKeyValueW(HKEY_CURRENT_USER, runKey, L"Local Connect", REG_SZ, target.c_str(),
                        DWORD((target.size() + 1) * 2));
    if (op == 0)
        RegDeleteKeyValueW(HKEY_CURRENT_USER, runKey, L"Local Connect");
    DWORD size = sizeof value;
    return RegGetValueW(HKEY_CURRENT_USER, runKey, L"Local Connect", RRF_RT_REG_SZ, nullptr, value, &size) ==
               ERROR_SUCCESS &&
           target == value;
}

extern "C" unsigned lc_sequence()
{
    return GetClipboardSequenceNumber();
}
static UINT marker()
{
    return RegisterClipboardFormatW(L"LocalConnect.Private.v1");
}
static bool excluded(const wchar_t *name)
{
    UINT format = RegisterClipboardFormatW(name);
    if (!IsClipboardFormatAvailable(format))
        return false;
    HANDLE data = GetClipboardData(format);
    if (!data || GlobalSize(data) < sizeof(DWORD))
        return true;
    auto value = static_cast<DWORD *>(GlobalLock(data));
    if (!value)
        return true;
    bool deny = (*value == 0);
    GlobalUnlock(data);
    return deny;
}
extern "C" bool lc_local_drive(wchar_t letter)
{
    wchar_t drive[] = {letter, L':', L'\\', 0};
    UINT kind = GetDriveTypeW(drive);
    return kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE;
}
struct CloseClip
{
    ~CloseClip()
    {
        CloseClipboard();
    }
};
extern "C" int lc_read(unsigned *seq, wchar_t *data, int cap)
{
    if (!OpenClipboard(nullptr))
        return -1;
    CloseClip close;
    if (GetClipboardSequenceNumber() != *seq || IsClipboardFormatAvailable(marker()))
        return 0;
    if (IsClipboardFormatAvailable(RegisterClipboardFormatW(L"ExcludeClipboardContentFromMonitorProcessing")) ||
        excluded(L"CanIncludeInClipboardHistory") || excluded(L"CanUploadToCloudClipboard"))
        return IsClipboardFormatAvailable(CF_HDROP) ? -4 : 0;
    if (IsClipboardFormatAvailable(CF_HDROP))
    {
        auto files = static_cast<HDROP>(GetClipboardData(CF_HDROP));
        if (!files)
            return -1;
        unsigned count = DragQueryFileW(files, 0xffffffff, nullptr, 0);
        if (!count || count > 100)
            return -2;
        int pos = 0;
        for (unsigned i = 0; i < count; i++)
        {
            UINT len = DragQueryFileW(files, i, nullptr, 0);
            if (len == 0 || len >= 32767 || pos + int(len) + 2 > cap)
                return -2;
            if (DragQueryFileW(files, i, data + pos, len + 1) != len)
                return -2;
            pos += int(len) + 1;
        }
        data[pos] = 0;
        // Explorer can render CF_HDROP on the first GetClipboardData. Sample the
        // resulting generation while we still hold the clipboard open.
        *seq = GetClipboardSequenceNumber();
        return 2;
    }
    if (IsClipboardFormatAvailable(CF_UNICODETEXT))
    {
        auto h = GetClipboardData(CF_UNICODETEXT);
        if (!h)
            return -1;
        auto p = static_cast<const wchar_t *>(GlobalLock(h));
        if (!p)
            return 0;
        size_t len = wcsnlen_s(p, GlobalSize(h) / 2);
        if (len < size_t(cap))
        {
            memcpy(data, p, len * 2);
            data[len] = 0;
        }
        GlobalUnlock(h);
        *seq = GetClipboardSequenceNumber();
        return len >= size_t(cap) ? -3 : 1;
    }
    return 0;
}
// A paste target can add feedback formats to a file drop. Keep the staged
// files while the original, marked drop still refers to our random directory.
extern "C" bool lc_drop_live(unsigned *seq, const wchar_t *first)
{
    if (!OpenClipboard(nullptr))
        return true; // Try again on the next cleanup tick.
    CloseClip close;
    if (!IsClipboardFormatAvailable(marker()) || !IsClipboardFormatAvailable(CF_HDROP))
        return false;
    auto files = static_cast<HDROP>(GetClipboardData(CF_HDROP));
    const auto n = files ? DragQueryFileW(files, 0, nullptr, 0) : 0;
    if (!n || n >= 32767 || n != wcslen(first))
        return false;
    std::vector<wchar_t> path(n + 1);
    if (DragQueryFileW(files, 0, path.data(), n + 1) != n || wcscmp(path.data(), first))
        return false;
    *seq = GetClipboardSequenceNumber();
    return true;
}
static bool put(UINT format, const void *p, size_t bytes)
{
    auto h = GlobalAlloc(GMEM_MOVEABLE, bytes);
    if (!h)
        return false;
    auto buf = GlobalLock(h);
    if (buf)
    {
        memcpy(buf, p, bytes);
        GlobalUnlock(h);
        if (SetClipboardData(format, h))
            return true;
    }
    GlobalFree(h);
    return false;
}
// Shell consumers that request an IShellItemArray need CFSTR_SHELLIDLIST.
// Build the CIDA only from this PC's verified staged files. An empty parent
// means the desktop, so each item is an absolute Shell ID list.
static std::vector<BYTE> shellSelection(const wchar_t *paths, unsigned len)
{
    Apartment com;
    std::vector<BYTE> ids(sizeof(USHORT), 0);
    std::vector<UINT> offsets{0};
    for (unsigned pos = 0; pos < len && paths[pos];)
    {
        auto n = wcsnlen_s(paths + pos, len - pos);
        if (n == len - pos || offsets.size() > 100)
            return {};
        auto pidl = ILCreateFromPathW(paths + pos);
        if (!pidl)
            return {}; // Keep CF_HDROP available for long paths.
        offsets.push_back(UINT(ids.size()));
        auto start = reinterpret_cast<const BYTE *>(pidl);
        ids.insert(ids.end(), start, start + ILGetSize(pidl));
        ILFree(pidl);
        pos += unsigned(n) + 1;
    }
    if (offsets.size() == 1)
        return {};
    UINT count = UINT(offsets.size() - 1);
    UINT header = UINT(sizeof(UINT) * (offsets.size() + 1));
    for (auto &offset : offsets)
        offset += header;
    std::vector<BYTE> block(header);
    memcpy(block.data(), &count, sizeof count);
    memcpy(block.data() + sizeof count, offsets.data(), header - sizeof count);
    block.insert(block.end(), ids.begin(), ids.end());
    return block;
}
// -1 is transient contention. Never retry after EmptyClipboard or if the
// destination clipboard has been replaced by the local user.
extern "C" int lc_write(unsigned *seq, int kind, const wchar_t *p, unsigned len)
{
    auto selection = kind == 2 ? shellSelection(p, len) : std::vector<BYTE>{};
    HWND owner = CreateWindowExW(0, L"STATIC", nullptr, 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, nullptr, nullptr);
    if (!owner)
        return false;
    if (!OpenClipboard(owner))
    {
        DestroyWindow(owner);
        return -1;
    }
    bool ok = false;
    if (GetClipboardSequenceNumber() == *seq && (kind != 0 || IsClipboardFormatAvailable(marker())) &&
        EmptyClipboard())
    {
        DWORD flag = 1;
        if (kind == 0)
            ok = true;
        else if (put(marker(), &flag, sizeof flag))
        {
            DWORD off = 0;
            put(RegisterClipboardFormatW(L"CanIncludeInClipboardHistory"), &off, sizeof off);
            put(RegisterClipboardFormatW(L"CanUploadToCloudClipboard"), &off, sizeof off);
            if (kind == 1)
                ok = put(CF_UNICODETEXT, p, len * 2);
            if (kind == 2)
            {
                std::vector<BYTE> block(sizeof(DROPFILES) + len * 2);
                auto f = reinterpret_cast<DROPFILES *>(block.data());
                f->pFiles = sizeof(DROPFILES);
                f->fWide = TRUE;
                memcpy(block.data() + sizeof(DROPFILES), p, len * 2);
                DWORD effect = DROPEFFECT_COPY;
                if (!selection.empty())
                    put(RegisterClipboardFormatW(CFSTR_SHELLIDLIST), selection.data(), selection.size());
                ok = put(RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT), &effect, sizeof effect) &&
                     put(CF_HDROP, block.data(), block.size());
            }
        }
        *seq = GetClipboardSequenceNumber();
    }
    CloseClipboard();
    DestroyWindow(owner);
    return ok;
}

extern "C" void lc_alert(const wchar_t *text)
{
    MessageBoxW(nullptr, text, L"Local Connect", MB_ICONERROR | MB_OK);
}
