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
extern "C" int lc_read(unsigned seq, wchar_t *data, int cap)
{
    if (!OpenClipboard(nullptr))
        return -1;
    CloseClip close;
    if (GetClipboardSequenceNumber() != seq || IsClipboardFormatAvailable(marker()) ||
        IsClipboardFormatAvailable(RegisterClipboardFormatW(L"ExcludeClipboardContentFromMonitorProcessing")) ||
        excluded(L"CanIncludeInClipboardHistory") || excluded(L"CanUploadToCloudClipboard"))
        return 0;
    if (IsClipboardFormatAvailable(CF_HDROP))
    {
        auto files = static_cast<HDROP>(GetClipboardData(CF_HDROP));
        if (!files)
            return 0;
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
        return 2;
    }
    if (IsClipboardFormatAvailable(CF_UNICODETEXT))
    {
        auto h = GetClipboardData(CF_UNICODETEXT);
        if (!h)
            return 0;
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
        return len >= size_t(cap) ? -3 : 1;
    }
    return 0;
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
extern "C" bool lc_write(unsigned expected, int kind, const wchar_t *p, unsigned len)
{
    HWND owner = CreateWindowExW(0, L"STATIC", nullptr, 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, nullptr, nullptr);
    if (!owner)
        return false;
    bool ok = false;
    if (OpenClipboard(owner))
    {
        if (GetClipboardSequenceNumber() == expected && (kind != 0 || IsClipboardFormatAvailable(marker())) &&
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
                    ok = put(CF_HDROP, block.data(), block.size());
                }
            }
        }
        CloseClipboard();
    }
    DestroyWindow(owner);
    return ok;
}

extern "C" void lc_alert(const wchar_t *text)
{
    MessageBoxW(nullptr, text, L"Local Connect", MB_ICONERROR | MB_OK);
}
